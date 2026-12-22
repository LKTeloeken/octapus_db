use std::collections::HashMap;
use std::time::Instant;

use mongodb::bson::{doc, Bson, Document};
use mongodb::{Client, ClientSession, Collection, Cursor, Database};

use crate::adapters::{expect_one_row, expect_one_row_without_transaction, RowWrite};
use crate::error::{Error, Result};
use crate::models::{
    EditableInfo, QueryColumnInfo, QueryOptions, QueryResult, RowChanges, RowEdit, RowInsert,
    StatementResult,
};

use super::command::{parse_command, MongoCommand};
use super::types::{
    bson_to_string, bson_type_name, is_compound, looks_like_compound, parse_field_value,
    parse_scalar,
};

pub async fn execute_query(
    db: &Database,
    database_name: &str,
    query: &str,
    options: QueryOptions,
) -> Result<QueryResult> {
    let command = parse_command(query)?;
    let start = Instant::now();

    let result = match command {
        MongoCommand::Find {
            collection,
            filter,
            projection,
        } => {
            let coll = db.collection::<Document>(&collection);

            let mut find = coll.find(filter.clone());
            if let Some(p) = projection {
                find = find.projection(p);
            }
            if !options.unlimited {
                find = find
                    .skip(options.offset.max(0) as u64)
                    .limit(options.limit + 1); // +1 to detect has_more
            }

            let cursor = find.await?;
            let cap = (!options.unlimited).then_some(options.limit as usize + 1);
            let mut docs = collect_cursor(cursor, cap).await?;

            let has_more = !options.unlimited && docs.len() as i64 > options.limit;
            if has_more {
                docs.truncate(options.limit as usize);
            }

            let total_count = if options.count_total {
                Some(coll.count_documents(filter).await? as i64)
            } else {
                None
            };

            let (columns, rows) = documents_to_table(&docs);
            let editable_info = editable_for(database_name, &collection, &columns);

            QueryResult {
                row_count: rows.len(),
                columns,
                rows,
                total_count,
                has_more,
                execution_time_ms: 0,
                editable_info,
            }
        }

        MongoCommand::FindOne {
            collection,
            filter,
            projection,
        } => {
            let coll = db.collection::<Document>(&collection);
            let mut find = coll.find_one(filter);
            if let Some(p) = projection {
                find = find.projection(p);
            }
            let docs: Vec<Document> = find.await?.into_iter().collect();
            let (columns, rows) = documents_to_table(&docs);
            let editable_info = editable_for(database_name, &collection, &columns);

            QueryResult {
                row_count: rows.len(),
                columns,
                rows,
                total_count: None,
                has_more: false,
                execution_time_ms: 0,
                editable_info,
            }
        }

        MongoCommand::Aggregate {
            collection,
            pipeline,
        } => {
            let coll = db.collection::<Document>(&collection);
            let cursor = coll.aggregate(pipeline).await?;
            // Cap aggregation output like a paginated query unless unlimited
            let cap = (!options.unlimited).then_some(options.limit as usize + 1);
            let mut docs = collect_cursor(cursor, cap).await?;

            let has_more = !options.unlimited && docs.len() as i64 > options.limit;
            if has_more {
                docs.truncate(options.limit as usize);
            }

            let (columns, rows) = documents_to_table(&docs);
            QueryResult {
                row_count: rows.len(),
                columns,
                rows,
                total_count: None,
                has_more,
                execution_time_ms: 0,
                editable_info: None,
            }
        }

        MongoCommand::CountDocuments { collection, filter } => {
            let count = db
                .collection::<Document>(&collection)
                .count_documents(filter)
                .await?;
            single_value_result("count", "long", Some(count.to_string()))
        }

        MongoCommand::Distinct {
            collection,
            field,
            filter,
        } => {
            let values = db
                .collection::<Document>(&collection)
                .distinct(&field, filter)
                .await?;
            let type_name = values
                .first()
                .map(bson_type_name)
                .unwrap_or("mixed")
                .to_string();
            let rows: Vec<Vec<Option<String>>> =
                values.iter().map(|v| vec![bson_to_string(v)]).collect();

            QueryResult {
                columns: vec![QueryColumnInfo {
                    name: field,
                    type_name,
                    type_oid: None,
                }],
                row_count: rows.len(),
                rows,
                total_count: None,
                has_more: false,
                execution_time_ms: 0,
                editable_info: None,
            }
        }

        // Write commands executed from the editor: return a summary table
        write_command => {
            let summary = run_write(db, write_command).await?;
            let columns = summary
                .keys()
                .map(|k| QueryColumnInfo {
                    name: k.clone(),
                    type_name: "long".into(),
                    type_oid: None,
                })
                .collect();
            let row: Vec<Option<String>> =
                summary.values().map(bson_to_string).collect();

            QueryResult {
                columns,
                rows: vec![row],
                row_count: 1,
                total_count: None,
                has_more: false,
                execution_time_ms: 0,
                editable_info: None,
            }
        }
    };

    Ok(QueryResult {
        execution_time_ms: start.elapsed().as_millis() as u64,
        ..result
    })
}

pub async fn execute_statement(db: &Database, statement: &str) -> Result<StatementResult> {
    let command = parse_command(statement)?;

    if !command.is_write() {
        return Err(Error::InvalidQuery(
            "Read commands must be executed as queries".into(),
        ));
    }

    let start = Instant::now();
    let summary = run_write(db, command).await?;

    let affected = summary
        .get("modifiedCount")
        .or_else(|| summary.get("deletedCount"))
        .or_else(|| summary.get("insertedCount"))
        .and_then(Bson::as_i64)
        .unwrap_or(0);

    Ok(StatementResult {
        affected_rows: affected as u64,
        execution_time_ms: start.elapsed().as_millis() as u64,
    })
}

pub async fn apply_row_edits(
    db: &Database,
    editable: &EditableInfo,
    edits: Vec<RowEdit>,
) -> Result<StatementResult> {
    let start = Instant::now();
    let affected = update_docs(db, editable, &edits, None).await?;

    Ok(StatementResult {
        affected_rows: affected,
        execution_time_ms: start.elapsed().as_millis() as u64,
    })
}

pub async fn insert_rows(
    db: &Database,
    editable: &EditableInfo,
    rows: Vec<RowInsert>,
) -> Result<StatementResult> {
    let start = Instant::now();
    let affected = insert_docs(db, editable, &rows, None).await?;

    Ok(StatementResult {
        affected_rows: affected,
        execution_time_ms: start.elapsed().as_millis() as u64,
    })
}

pub async fn delete_rows(
    db: &Database,
    editable: &EditableInfo,
    pk_values: Vec<Vec<Option<String>>>,
) -> Result<StatementResult> {
    let start = Instant::now();
    let affected = delete_docs(db, editable, &pk_values, None).await?;

    Ok(StatementResult {
        affected_rows: affected,
        execution_time_ms: start.elapsed().as_millis() as u64,
    })
}

/// Grava DELETE → INSERT → UPDATE. Transação no Mongo só existe em replica
/// set ou mongos: nesses, tudo vai numa sessão e um erro aborta o conjunto.
/// Num standalone não há como desfazer — as etapas valem uma a uma, como nas
/// três chamadas separadas, e o log avisa.
pub async fn save_row_changes(
    client: &Client,
    db: &Database,
    editable: &EditableInfo,
    changes: RowChanges,
) -> Result<StatementResult> {
    let start = Instant::now();

    let affected = if supports_transactions(db).await? {
        let mut session = client.start_session().await?;
        session.start_transaction().await?;

        match write_changes(db, editable, &changes, Some(&mut session)).await {
            Ok(affected) => {
                session.commit_transaction().await?;
                affected
            }
            Err(e) => {
                // O erro original é o que importa; um abort que falhe não
                // muda nada (o servidor descarta a transação no timeout)
                let _ = session.abort_transaction().await;
                return Err(e);
            }
        }
    } else {
        log::warn!(
            "MongoDB sem replica set: alterações da grade em {} gravadas sem transação",
            db.name()
        );
        write_changes(db, editable, &changes, None).await?
    };

    Ok(StatementResult {
        affected_rows: affected,
        execution_time_ms: start.elapsed().as_millis() as u64,
    })
}

/// Replica set (`setName`) ou mongos (`msg: "isdbgrid"`) — onde há transação.
async fn supports_transactions(db: &Database) -> Result<bool> {
    let hello = db.run_command(doc! { "hello": 1 }).await?;
    Ok(hello.contains_key("setName") || hello.get_str("msg").is_ok_and(|m| m == "isdbgrid"))
}

async fn write_changes(
    db: &Database,
    editable: &EditableInfo,
    changes: &RowChanges,
    mut session: Option<&mut ClientSession>,
) -> Result<u64> {
    let mut affected = delete_docs(db, editable, &changes.deletes, session.as_deref_mut()).await?;
    affected += insert_docs(db, editable, &changes.inserts, session.as_deref_mut()).await?;
    affected += update_docs(db, editable, &changes.edits, session).await?;
    Ok(affected)
}

async fn update_docs(
    db: &Database,
    editable: &EditableInfo,
    edits: &[RowEdit],
    mut session: Option<&mut ClientSession>,
) -> Result<u64> {
    let coll = db.collection::<Document>(&editable.table);
    let mut total_modified: u64 = 0;
    let mut sampled = HashMap::new();

    for edit in edits {
        if edit.changes.is_empty() {
            continue;
        }

        let id_value = edit
            .pk_values
            .first()
            .and_then(|v| v.as_deref())
            .ok_or_else(|| Error::InvalidQuery("Missing _id value for edit".into()))?;

        let filter = doc! { "_id": { "$in": scalar_variants(id_value) } };

        // Tipo atual dos campos editados: object/array volta a ser documento
        let projection: Document = edit
            .changes
            .iter()
            .filter(|(_, value)| value.is_some())
            .map(|(field, _)| (field.clone(), Bson::Int32(1)))
            .collect();
        let current = if projection.is_empty() {
            None
        } else {
            find_one_in(&coll, filter.clone(), projection, session.as_deref_mut()).await?
        };

        let mut set_doc = Document::new();
        for (field, value) in &edit.changes {
            let bson = match value {
                None => Bson::Null,
                Some(raw) => {
                    let compound = match current.as_ref().and_then(|d| d.get(field)) {
                        Some(Bson::Null) | None => {
                            looks_like_compound(raw)
                                && sampled_compound(
                                    &coll,
                                    field,
                                    &mut sampled,
                                    session.as_deref_mut(),
                                )
                                .await?
                        }
                        Some(existing) => is_compound(existing),
                    };
                    parse_field_value(field, raw, compound)?
                }
            };
            set_doc.insert(field.clone(), bson);
        }

        let update = coll.update_one(filter, doc! { "$set": set_doc });
        let result = match session.as_deref_mut() {
            Some(s) => update.session(s).await?,
            None => update.await?,
        };
        // Achado, e não modificado: regravar o mesmo valor não modifica nada
        expect_one_document(
            RowWrite::Update,
            result.matched_count,
            editable,
            &edit.pk_values,
            session.is_some(),
        )?;

        total_modified += result.modified_count;
    }

    Ok(total_modified)
}

async fn insert_docs(
    db: &Database,
    editable: &EditableInfo,
    rows: &[RowInsert],
    mut session: Option<&mut ClientSession>,
) -> Result<u64> {
    let coll = db.collection::<Document>(&editable.table);
    let mut total_inserted: u64 = 0;
    let mut sampled = HashMap::new();

    for row in rows {
        // Only filled fields are written; omitting `_id` lets MongoDB
        // generate an ObjectId automatically.
        if row.values.is_empty() {
            continue;
        }

        // Linha nova não tem documento para consultar: o tipo vem da coleção
        let mut document = Document::new();
        for (field, value) in &row.values {
            let bson = match value {
                None => Bson::Null,
                Some(raw) => {
                    let compound = looks_like_compound(raw)
                        && sampled_compound(&coll, field, &mut sampled, session.as_deref_mut())
                            .await?;
                    parse_field_value(field, raw, compound)?
                }
            };
            document.insert(field.clone(), bson);
        }

        let insert = coll.insert_one(document);
        match session.as_deref_mut() {
            Some(s) => insert.session(s).await?,
            None => insert.await?,
        };
        total_inserted += 1;
    }

    Ok(total_inserted)
}

async fn delete_docs(
    db: &Database,
    editable: &EditableInfo,
    pk_values: &[Vec<Option<String>>],
    mut session: Option<&mut ClientSession>,
) -> Result<u64> {
    let coll = db.collection::<Document>(&editable.table);
    let mut total_deleted: u64 = 0;

    for pk in pk_values {
        let id_value = pk
            .first()
            .and_then(|v| v.as_deref())
            .ok_or_else(|| Error::InvalidQuery("Missing _id value for delete".into()))?;

        let delete = coll.delete_one(doc! { "_id": { "$in": scalar_variants(id_value) } });
        let result = match session.as_deref_mut() {
            Some(s) => delete.session(s).await?,
            None => delete.await?,
        };
        expect_one_document(RowWrite::Delete, result.deleted_count, editable, pk, session.is_some())?;

        total_deleted += result.deleted_count;
    }

    Ok(total_deleted)
}

/// Documento que não foi achado é erro. Dentro de uma transação quem chama a
/// aborta; fora dela, a mensagem avisa que o que veio antes já valeu.
fn expect_one_document(
    write: RowWrite,
    affected: u64,
    editable: &EditableInfo,
    pk_values: &[Option<String>],
    in_transaction: bool,
) -> Result<()> {
    let expect = if in_transaction {
        expect_one_row
    } else {
        expect_one_row_without_transaction
    };
    expect(write, affected, &editable.primary_key_columns, pk_values)
}

async fn find_one_in(
    coll: &Collection<Document>,
    filter: Document,
    projection: Document,
    session: Option<&mut ClientSession>,
) -> Result<Option<Document>> {
    let find = coll.find_one(filter).projection(projection);
    Ok(match session {
        Some(s) => find.session(s).await?,
        None => find.await?,
    })
}

/// Se `field` é object/array na coleção, pelo primeiro documento em que tem
/// valor — o mesmo critério da coluna na grade (`documents_to_table`). Vale
/// para linhas novas e campos ausentes no documento editado; `cache` guarda a
/// resposta por campo durante uma gravação.
async fn sampled_compound(
    coll: &Collection<Document>,
    field: &str,
    cache: &mut HashMap<String, bool>,
    session: Option<&mut ClientSession>,
) -> Result<bool> {
    if let Some(&compound) = cache.get(field) {
        return Ok(compound);
    }
    let sample = find_one_in(
        coll,
        doc! { field: { "$exists": true, "$ne": Bson::Null } },
        doc! { field: 1 },
        session,
    )
    .await?;
    let compound = sample
        .as_ref()
        .and_then(|d| d.get(field))
        .is_some_and(is_compound);
    cache.insert(field.to_string(), compound);
    Ok(compound)
}

// ─────────────────────────────────────────────────────────────────────────────
// Shared helpers (also used by browse.rs)
// ─────────────────────────────────────────────────────────────────────────────

/// Flatten documents into a tabular result: columns are the union of top-level
/// keys (`_id` first, then first-seen order), values are display strings.
pub fn documents_to_table(
    docs: &[Document],
) -> (Vec<QueryColumnInfo>, Vec<Vec<Option<String>>>) {
    let mut column_names: Vec<String> = Vec::new();
    let mut column_types: Vec<&'static str> = Vec::new();

    for doc in docs {
        for (key, value) in doc {
            match column_names.iter().position(|c| c == key) {
                Some(idx) => {
                    if column_types[idx] == "null" && !matches!(value, Bson::Null) {
                        column_types[idx] = bson_type_name(value);
                    }
                }
                None => {
                    if key == "_id" {
                        column_names.insert(0, key.clone());
                        column_types.insert(0, bson_type_name(value));
                    } else {
                        column_names.push(key.clone());
                        column_types.push(bson_type_name(value));
                    }
                }
            }
        }
    }

    let rows: Vec<Vec<Option<String>>> = docs
        .iter()
        .map(|doc| {
            column_names
                .iter()
                .map(|col| doc.get(col).and_then(bson_to_string))
                .collect()
        })
        .collect();

    let columns = column_names
        .into_iter()
        .zip(column_types)
        .map(|(name, type_name)| QueryColumnInfo {
            name,
            type_name: type_name.to_string(),
            type_oid: None,
        })
        .collect();

    (columns, rows)
}

/// Documents are editable by `_id` when it is present in the result.
pub fn editable_for(
    database: &str,
    collection: &str,
    columns: &[QueryColumnInfo],
) -> Option<EditableInfo> {
    let id_index = columns.iter().position(|c| c.name == "_id")?;
    Some(EditableInfo {
        schema: database.to_string(),
        table: collection.to_string(),
        primary_key_columns: vec!["_id".to_string()],
        primary_key_column_indices: vec![id_index],
    })
}

/// All plausible BSON interpretations of a frontend string value, so filters
/// match regardless of how the value is stored (e.g. `42` vs `"42"`).
pub fn scalar_variants(raw: &str) -> Vec<Bson> {
    let parsed = parse_scalar(raw);
    if matches!(parsed, Bson::String(_)) {
        vec![parsed]
    } else {
        vec![parsed, Bson::String(raw.to_string())]
    }
}

pub async fn collect_cursor(
    mut cursor: Cursor<Document>,
    cap: Option<usize>,
) -> Result<Vec<Document>> {
    let mut docs = Vec::new();
    while cursor.advance().await? {
        docs.push(cursor.deserialize_current()?);
        if let Some(max) = cap {
            if docs.len() >= max {
                break;
            }
        }
    }
    Ok(docs)
}

fn single_value_result(name: &str, type_name: &str, value: Option<String>) -> QueryResult {
    QueryResult {
        columns: vec![QueryColumnInfo {
            name: name.to_string(),
            type_name: type_name.to_string(),
            type_oid: None,
        }],
        rows: vec![vec![value]],
        row_count: 1,
        total_count: None,
        has_more: false,
        execution_time_ms: 0,
        editable_info: None,
    }
}

/// Execute a write command, returning a shell-like summary document.
async fn run_write(db: &Database, command: MongoCommand) -> Result<Document> {
    let summary = match command {
        MongoCommand::InsertOne {
            collection,
            document,
        } => {
            let result = db
                .collection::<Document>(&collection)
                .insert_one(document)
                .await?;
            doc! { "insertedCount": 1_i64, "insertedId": result.inserted_id }
        }
        MongoCommand::InsertMany {
            collection,
            documents,
        } => {
            let result = db
                .collection::<Document>(&collection)
                .insert_many(documents)
                .await?;
            doc! { "insertedCount": result.inserted_ids.len() as i64 }
        }
        MongoCommand::UpdateOne {
            collection,
            filter,
            update,
        } => {
            let result = db
                .collection::<Document>(&collection)
                .update_one(filter, update)
                .await?;
            doc! {
                "matchedCount": result.matched_count as i64,
                "modifiedCount": result.modified_count as i64,
            }
        }
        MongoCommand::UpdateMany {
            collection,
            filter,
            update,
        } => {
            let result = db
                .collection::<Document>(&collection)
                .update_many(filter, update)
                .await?;
            doc! {
                "matchedCount": result.matched_count as i64,
                "modifiedCount": result.modified_count as i64,
            }
        }
        MongoCommand::DeleteOne { collection, filter } => {
            let result = db
                .collection::<Document>(&collection)
                .delete_one(filter)
                .await?;
            doc! { "deletedCount": result.deleted_count as i64 }
        }
        MongoCommand::DeleteMany { collection, filter } => {
            let result = db
                .collection::<Document>(&collection)
                .delete_many(filter)
                .await?;
            doc! { "deletedCount": result.deleted_count as i64 }
        }
        MongoCommand::Drop { collection } => {
            db.collection::<Document>(&collection).drop().await?;
            doc! { "dropped": Bson::String(collection) }
        }
        read => {
            return Err(Error::InvalidQuery(format!(
                "Not a write command: {read:?}"
            )))
        }
    };

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::mongo::MongoAdapter;
    use crate::adapters::DatabaseAdapter;
    use crate::models::{DatabaseType, Server, SslMode};

    fn server(connection_uri: &str) -> Server {
        Server {
            id: Some(1),
            name: "e2e".into(),
            db_type: DatabaseType::Mongodb,
            host: String::new(),
            port: 0,
            username: String::new(),
            password: String::new(),
            default_database: None,
            ssl_mode: SslMode::Disable,
            ssl_root_cert: None,
            connection_uri: Some(connection_uri.into()),
            scope_databases: None,
            scope_schemas: None,
            group_id: None,
            assistant_sample_values: false,
            display_timezone: None,
            created_at: 0,
        }
    }

    /// Recria `pessoas` com os `_id` 1, 2 e 3.
    async fn seed(adapter: &MongoAdapter) {
        let coll = adapter.db().collection::<Document>("pessoas");
        coll.drop().await.unwrap();
        coll.insert_many(vec![
            doc! { "_id": 1, "nome": "Ana" },
            doc! { "_id": 2, "nome": "Bia" },
            doc! { "_id": 3, "nome": "Caio" },
        ])
        .await
        .unwrap();
    }

    async fn ids(adapter: &MongoAdapter) -> Vec<i32> {
        let coll = adapter.db().collection::<Document>("pessoas");
        let docs = collect_cursor(coll.find(doc! {}).sort(doc! { "_id": 1 }).await.unwrap(), None)
            .await
            .unwrap();
        docs.iter().map(|d| d.get_i32("_id").unwrap()).collect()
    }

    /// DELETE de 1 passa, o INSERT de `_id` 3 (repetido) falha.
    fn failing_changes() -> RowChanges {
        RowChanges {
            deletes: vec![vec![Some("1".into())]],
            inserts: vec![RowInsert {
                values: vec![("_id".into(), Some("3".into())), ("nome".into(), Some("Outro".into()))],
            }],
            edits: vec![],
        }
    }

    fn editable() -> EditableInfo {
        EditableInfo {
            schema: String::new(),
            table: "pessoas".into(),
            primary_key_columns: vec!["_id".into()],
            primary_key_column_indices: vec![0],
        }
    }

    #[tokio::test]
    #[ignore = "requires a mongodb replica set on localhost:27018 (no auth)"]
    async fn e2e_save_row_changes_rolls_back_on_replica_set() {
        let adapter = MongoAdapter::new(
            &server("mongodb://localhost:27018/?directConnection=true"),
            "octapus_e2e_save",
        )
        .await
        .unwrap();
        seed(&adapter).await;

        adapter
            .save_row_changes(&editable(), failing_changes())
            .await
            .unwrap_err();
        // A transação abortou: o DELETE de 1 não valeu
        assert_eq!(ids(&adapter).await, vec![1, 2, 3]);

        adapter.db().drop().await.unwrap();
    }

    /// Standalone não tem transação: as etapas valem uma a uma, como antes.
    #[tokio::test]
    #[ignore = "requires local mongodb on localhost:27017 (no auth)"]
    async fn e2e_save_row_changes_without_transactions_on_standalone() {
        let adapter = MongoAdapter::new(&server("mongodb://localhost:27017"), "octapus_e2e_save")
            .await
            .unwrap();
        seed(&adapter).await;

        adapter
            .save_row_changes(&editable(), failing_changes())
            .await
            .unwrap_err();
        assert_eq!(ids(&adapter).await, vec![2, 3]);

        adapter.db().drop().await.unwrap();
    }

    /// Porta de um dos dois servidores dos e2e, ou a padrão de cada um.
    fn e2e_uri(variable: &str, default_port: u16) -> String {
        let port = std::env::var(variable).ok().and_then(|port| port.parse().ok()).unwrap_or(default_port);
        format!("mongodb://localhost:{port}/?directConnection=true")
    }

    /// O documento que outra pessoa removeu é erro, não "salvo"; regravar o
    /// mesmo valor (nada modificado, mas achado) não é.
    #[tokio::test]
    #[ignore = "requires mongodb: OCTAPUS_E2E_MONGO_PORT (27017) and a replica set on OCTAPUS_E2E_MONGO_RS_PORT (27018)"]
    async fn e2e_saving_a_document_that_is_gone_is_an_error() {
        for (uri, transactions) in [
            (e2e_uri("OCTAPUS_E2E_MONGO_RS_PORT", 27018), true),
            (e2e_uri("OCTAPUS_E2E_MONGO_PORT", 27017), false),
        ] {
            let adapter = MongoAdapter::new(&server(&uri), "octapus_e2e_missing").await.unwrap();
            let edit = |id: &str, nome: &str| RowEdit {
                pk_values: vec![Some(id.into())],
                changes: vec![("nome".into(), Some(nome.into()))],
            };

            seed(&adapter).await;
            let same = RowChanges { edits: vec![edit("2", "x"), edit("2", "x")], ..Default::default() };
            adapter.save_row_changes(&editable(), same).await.unwrap();

            for missing in [
                RowChanges {
                    deletes: vec![vec![Some("1".into())]],
                    edits: vec![edit("9", "x")],
                    ..Default::default()
                },
                RowChanges {
                    deletes: vec![vec![Some("1".into())], vec![Some("9".into())]],
                    ..Default::default()
                },
            ] {
                seed(&adapter).await;
                let error = match adapter.save_row_changes(&editable(), missing.clone()).await {
                    Ok(result) => panic!("disse que salvou ({}): {missing:?}", result.affected_rows),
                    Err(error) => error.to_string(),
                };
                assert!(error.contains("_id = 9") && error.contains("ecarregue"), "{error}");
                // Com transação nada valeu; sem ela, a mensagem não promete isso
                assert_eq!(error.contains("Nada foi gravado"), transactions, "{error}");
                let expected = if transactions { vec![1, 2, 3] } else { vec![2, 3] };
                assert_eq!(ids(&adapter).await, expected);
            }
            adapter.db().drop().await.unwrap();
        }
    }

    /// Campo object/array editado na grade volta a ser documento/array; campo
    /// string com texto JSON continua string.
    #[tokio::test]
    #[ignore = "requires local mongodb on localhost:27017 (no auth)"]
    async fn e2e_edits_keep_object_and_array_types() {
        let adapter = MongoAdapter::new(&server("mongodb://localhost:27017"), "octapus_e2e_types")
            .await
            .unwrap();
        let coll = adapter.db().collection::<Document>("pessoas");
        coll.drop().await.unwrap();
        coll.insert_one(doc! { "_id": 1, "meta": { "a": 1 }, "tags": ["x"], "obs": "texto" })
            .await
            .unwrap();

        adapter
            .save_row_changes(
                &editable(),
                RowChanges {
                    deletes: vec![],
                    inserts: vec![RowInsert {
                        values: vec![
                            ("_id".into(), Some("2".into())),
                            ("tags".into(), Some(r#"["y","z"]"#.into())),
                        ],
                    }],
                    edits: vec![RowEdit {
                        pk_values: vec![Some("1".into())],
                        changes: vec![
                            (
                                "meta".into(),
                                Some(r#"{"autor": {"$oid": "507f1f77bcf86cd799439011"}}"#.into()),
                            ),
                            ("tags".into(), Some(r#"["x","w"]"#.into())),
                            ("obs".into(), Some(r#"{"ainda": "string"}"#.into())),
                        ],
                    }],
                },
            )
            .await
            .unwrap();

        let one = coll.find_one(doc! { "_id": 1 }).await.unwrap().unwrap();
        assert!(matches!(
            one.get_document("meta").unwrap().get("autor"),
            Some(Bson::ObjectId(_))
        ));
        assert_eq!(one.get_array("tags").unwrap().len(), 2);
        assert_eq!(one.get_str("obs").unwrap(), r#"{"ainda": "string"}"#);

        let two = coll.find_one(doc! { "_id": 2_i64 }).await.unwrap().unwrap();
        assert_eq!(two.get_array("tags").unwrap().len(), 2);

        adapter.db().drop().await.unwrap();
    }
}
