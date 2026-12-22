use std::collections::HashMap;
use std::time::Instant;

use rusqlite::types::Value;
use rusqlite::{params_from_iter, Batch, Connection, Transaction};
use sqlparser::ast::{Expr, GroupByExpr, SelectItem, SetExpr, Statement as SqlStatement, TableFactor};
use sqlparser::dialect::SQLiteDialect;
use sqlparser::parser::Parser;

use crate::adapters::{expect_one_row, statement_body, RowWrite};
use crate::error::{Error, Result};
use crate::models::{
    EditableInfo, QueryColumnInfo, QueryOptions, QueryResult, RowChanges, RowEdit, RowInsert,
    StatementResult,
};

use super::util::{
    coerce_value, db_err, displayed_as, pk_columns, quote_ident, storage_class_name, table_columns,
    value_to_string,
};

pub fn execute_query(
    conn: &Connection,
    query: &str,
    options: QueryOptions,
    database: &str,
) -> Result<QueryResult> {
    // Sem comentários e `;` nas pontas: a query vai dentro de uma subquery para
    // paginar, e um `-- comentário` na última linha engoliria o fechamento dela.
    let trimmed = statement_body(query);

    if trimmed.is_empty() {
        return Err(Error::InvalidQuery("Empty query".into()));
    }

    // O `prepare` do rusqlite compila só o primeiro statement e ignora o resto
    // em silêncio; o `Batch` compila um por vez, sem executar, e mostra se sobrou
    // texto depois dele.
    let mut batch = Batch::new(conn, trimmed);
    let returns_rows = match batch.next().map_err(db_err)? {
        Some(first) => first.column_count() > 0,
        None => false,
    };

    // Statement sem colunas não devolve linhas (INSERT/UPDATE/DDL no editor
    // livre). Nesse caso o texto original roda inteiro por `execute_statement`,
    // que aceita script com vários comandos.
    if !returns_rows {
        let statement = execute_statement(conn, trimmed)?;

        return Ok(QueryResult {
            columns: vec![],
            rows: vec![],
            row_count: 0,
            total_count: None,
            has_more: false,
            execution_time_ms: statement.execution_time_ms,
            editable_info: None,
        });
    }

    // Query que devolve linhas roda sozinha: o "carregar mais" e o COUNT do
    // rodapé reexecutam o texto, e uma escrita no meio do script rodaria de
    // novo a cada página. O segundo statement só é compilado, nunca executado.
    if batch.next().map_err(db_err)?.is_some() {
        return Err(Error::InvalidQuery(
            "A query that returns rows must be run on its own, not as part of a script".into(),
        ));
    }

    // Só o que tem corpo de SELECT pode entrar numa subquery para paginar; um
    // PRAGMA devolve linhas mas quebraria dentro do `SELECT * FROM (...)`.
    let wrappable = is_wrappable(trimmed);

    let (exec_query, limit) = if wrappable && !options.unlimited {
        // limit/offset são i64 do próprio QueryOptions, então interpolar não
        // abre brecha — e um parâmetro ligado colidiria com um `?` que o
        // usuário tenha escrito na query.
        (
            format!(
                "SELECT * FROM ({trimmed}) LIMIT {} OFFSET {}",
                options.limit + 1, // +1 para descobrir o has_more sem outra query
                options.offset
            ),
            Some(options.limit),
        )
    } else {
        (trimmed.to_string(), None)
    };

    let start = Instant::now();
    let mut stmt = conn.prepare(&exec_query).map_err(db_err)?;

    let mut columns: Vec<QueryColumnInfo> = stmt
        .columns()
        .iter()
        .map(|column| QueryColumnInfo {
            name: column.name().to_string(),
            // Tipo declarado no CREATE TABLE; expressão não tem, e aí o nome
            // sai da classe de armazenamento da primeira linha (logo abaixo).
            type_name: column.decl_type().unwrap_or_default().to_string(),
            // Sem equivalente ao OID do Postgres
            type_oid: None,
        })
        .collect();

    let mut result_rows: Vec<Vec<Option<String>>> = Vec::new();
    let mut rows = stmt.query([]).map_err(db_err)?;
    let mut first_row = true;

    while let Some(row) = rows.next().map_err(db_err)? {
        let mut cells = Vec::with_capacity(columns.len());

        for (index, column) in columns.iter_mut().enumerate() {
            let value = row.get_ref(index).map_err(db_err)?;

            if first_row && column.type_name.is_empty() {
                column.type_name = storage_class_name(value).to_string();
            }

            cells.push(value_to_string(value));
        }

        result_rows.push(cells);
        first_row = false;
    }

    let execution_time_ms = start.elapsed().as_millis() as u64;

    let has_more = matches!(limit, Some(l) if result_rows.len() as i64 > l);
    if let Some(l) = limit {
        result_rows.truncate(l as usize);
    }

    // Sem total a query continua valendo: o COUNT é só a contagem do rodapé.
    let total_count = if options.count_total && wrappable {
        conn.query_row(
            &format!("SELECT COUNT(*) FROM ({trimmed})"),
            [],
            |row| row.get::<_, i64>(0),
        )
        .ok()
    } else {
        None
    };

    let editable_info = if wrappable {
        detect_editable_info(conn, trimmed, database, &columns)
    } else {
        None
    };

    Ok(QueryResult {
        row_count: result_rows.len(),
        columns,
        rows: result_rows,
        total_count,
        has_more,
        execution_time_ms,
        editable_info,
    })
}

pub fn execute_statement(conn: &Connection, statement: &str) -> Result<StatementResult> {
    let start = Instant::now();

    // `execute_batch` aceita DDL e script com vários comandos; o `execute`
    // pararia no primeiro e recusaria statement que devolve linhas.
    conn.execute_batch(statement).map_err(db_err)?;

    Ok(StatementResult {
        // `changes()` conta só o último comando: num script de vários INSERTs o
        // rodapé mostra o do fim, não a soma. O SQLite expõe o acumulado em
        // `sqlite3_total_changes`, que o rusqlite 0.31 ainda não embrulha.
        affected_rows: conn.changes(),
        execution_time_ms: start.elapsed().as_millis() as u64,
    })
}

pub fn apply_row_edits(
    conn: &mut Connection,
    editable: &EditableInfo,
    edits: Vec<RowEdit>,
) -> Result<StatementResult> {
    save_row_changes(
        conn,
        editable,
        RowChanges {
            edits,
            ..Default::default()
        },
    )
}

pub fn insert_rows(
    conn: &mut Connection,
    editable: &EditableInfo,
    rows: Vec<RowInsert>,
) -> Result<StatementResult> {
    save_row_changes(
        conn,
        editable,
        RowChanges {
            inserts: rows,
            ..Default::default()
        },
    )
}

pub fn delete_rows(
    conn: &mut Connection,
    editable: &EditableInfo,
    pk_values: Vec<Vec<Option<String>>>,
) -> Result<StatementResult> {
    save_row_changes(
        conn,
        editable,
        RowChanges {
            deletes: pk_values,
            ..Default::default()
        },
    )
}

/// Grava DELETE → INSERT → UPDATE numa transação só: um erro em qualquer
/// etapa, ou uma linha que não foi achada, derruba o `Transaction` sem `commit`, e o rusqlite faz o ROLLBACK.
pub fn save_row_changes(
    conn: &mut Connection,
    editable: &EditableInfo,
    changes: RowChanges,
) -> Result<StatementResult> {
    if changes.deletes.is_empty() && changes.inserts.is_empty() && changes.edits.is_empty() {
        return Ok(no_op());
    }

    let types = column_types(conn, &editable.table)?;

    let start = Instant::now();
    let tx = conn.transaction().map_err(db_err)?;

    let mut total_affected = delete_in_tx(&tx, editable, &types, &changes.deletes)?;
    total_affected += insert_in_tx(&tx, editable, &types, &changes.inserts)?;
    total_affected += update_in_tx(&tx, editable, &types, &changes.edits)?;

    tx.commit().map_err(db_err)?;

    Ok(StatementResult {
        affected_rows: total_affected,
        execution_time_ms: start.elapsed().as_millis() as u64,
    })
}

fn update_in_tx(
    tx: &Transaction<'_>,
    editable: &EditableInfo,
    types: &HashMap<String, String>,
    edits: &[RowEdit],
) -> Result<u64> {
    let mut total_affected: u64 = 0;

    for edit in edits {
        if edit.changes.is_empty() {
            continue;
        }

        if edit.pk_values.len() != editable.primary_key_columns.len() {
            return Err(Error::InvalidQuery(
                "Primary key value count does not match primary key columns".into(),
            ));
        }

        let mut params: Vec<Value> = Vec::new();

        // ── SET ──────────────────────────────────────────────────────────
        let mut set_clauses: Vec<String> = Vec::new();
        for (column, value) in &edit.changes {
            params.push(coerce_value(value.as_deref(), declared_type(types, column)?)?);
            set_clauses.push(format!("{} = ?{}", quote_ident(column), params.len()));
        }

        // ── WHERE (identifica a linha pela PK) ───────────────────────────
        let sql = format!(
            "UPDATE {} SET {} WHERE {}",
            quote_ident(&editable.table),
            set_clauses.join(", "),
            row_filter(editable, types, &edit.pk_values, &mut params)?,
        );

        let affected = tx
            .execute(&sql, params_from_iter(params))
            .map_err(|e| Error::Query(format!("Failed to update row: {e}")))?;
        expect_one_row(RowWrite::Update, affected as u64, &editable.primary_key_columns, &edit.pk_values)?;

        total_affected += affected as u64;
    }

    Ok(total_affected)
}

fn insert_in_tx(
    tx: &Transaction<'_>,
    editable: &EditableInfo,
    types: &HashMap<String, String>,
    rows: &[RowInsert],
) -> Result<u64> {
    let mut total_affected: u64 = 0;

    for row in rows {
        // Só as colunas preenchidas são enviadas; as de fora ficam com o
        // default da tabela (AUTOINCREMENT, DEFAULT, rowid).
        if row.values.is_empty() {
            continue;
        }

        let mut params: Vec<Value> = Vec::new();
        let mut columns: Vec<String> = Vec::new();
        let mut placeholders: Vec<String> = Vec::new();

        for (column, value) in &row.values {
            params.push(coerce_value(value.as_deref(), declared_type(types, column)?)?);
            columns.push(quote_ident(column));
            placeholders.push(format!("?{}", params.len()));
        }

        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            quote_ident(&editable.table),
            columns.join(", "),
            placeholders.join(", "),
        );

        let affected = tx
            .execute(&sql, params_from_iter(params))
            .map_err(|e| Error::Query(format!("Failed to insert row: {e}")))?;

        total_affected += affected as u64;
    }

    Ok(total_affected)
}

fn delete_in_tx(
    tx: &Transaction<'_>,
    editable: &EditableInfo,
    types: &HashMap<String, String>,
    pk_values: &[Vec<Option<String>>],
) -> Result<u64> {
    let mut total_affected: u64 = 0;

    for pk in pk_values {
        if pk.len() != editable.primary_key_columns.len() {
            return Err(Error::InvalidQuery(
                "Primary key value count does not match primary key columns".into(),
            ));
        }

        let mut params: Vec<Value> = Vec::new();
        let sql = format!(
            "DELETE FROM {} WHERE {}",
            quote_ident(&editable.table),
            row_filter(editable, types, pk, &mut params)?,
        );

        let affected = tx
            .execute(&sql, params_from_iter(params))
            .map_err(|e| Error::Query(format!("Failed to delete row: {e}")))?;
        expect_one_row(RowWrite::Delete, affected as u64, &editable.primary_key_columns, pk)?;

        total_affected += affected as u64;
    }

    Ok(total_affected)
}

/// O `WHERE` que acha a linha pela PK exibida na grade. A chave é procurada
/// como ela pode estar gravada, e não convertida para o tipo da coluna: numa
/// coluna sem tipo o `5` da grade pode ser o inteiro, que não é igual ao texto
/// `'5'`. Se dois valores gravados aparecem iguais, a consulta acha as duas
/// linhas e a gravação é recusada (`expect_one_row`).
fn row_filter(
    editable: &EditableInfo,
    types: &HashMap<String, String>,
    pk_values: &[Option<String>],
    params: &mut Vec<Value>,
) -> Result<String> {
    let mut clauses: Vec<String> = Vec::new();
    for (column, value) in editable.primary_key_columns.iter().zip(pk_values) {
        // Coluna desconhecida é erro, não uma string: `"x"` sem coluna `x` o
        // SQLite lê como texto
        declared_type(types, column)?;
        let ident = quote_ident(column);

        let Some(raw) = value.as_deref() else {
            clauses.push(format!("{ident} IS NULL"));
            continue;
        };
        let matches: Vec<String> = displayed_as(raw)
            .into_iter()
            .map(|candidate| {
                params.push(candidate);
                format!("{ident} = ?{}", params.len())
            })
            .collect();
        clauses.push(format!("({})", matches.join(" OR ")));
    }
    Ok(clauses.join(" AND "))
}

pub fn execute_transaction(
    conn: &mut Connection,
    statements: Vec<String>,
) -> Result<Vec<StatementResult>> {
    let tx = conn.transaction().map_err(db_err)?;
    let mut results = Vec::with_capacity(statements.len());

    for statement in &statements {
        let start = Instant::now();
        tx.execute_batch(statement).map_err(db_err)?;

        results.push(StatementResult {
            // Mesma ressalva do `execute_statement` sobre scripts
            affected_rows: tx.changes(),
            execution_time_ms: start.elapsed().as_millis() as u64,
        });
    }

    tx.commit().map_err(db_err)?;

    Ok(results)
}

// ─────────────────────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────────────────────

fn no_op() -> StatementResult {
    StatementResult {
        affected_rows: 0,
        execution_time_ms: 0,
    }
}

/// Tipo declarado de cada coluna, usado pela coerção por afinidade.
fn column_types(conn: &Connection, table: &str) -> Result<HashMap<String, String>> {
    Ok(table_columns(conn, table)?
        .into_iter()
        .map(|column| (column.name, column.declared_type))
        .collect())
}

fn declared_type<'a>(types: &'a HashMap<String, String>, column: &str) -> Result<&'a str> {
    types
        .get(column)
        .map(String::as_str)
        .ok_or_else(|| Error::InvalidQuery(format!("Unknown column: {column}")))
}

fn is_wrappable(query: &str) -> bool {
    let first_word = query.split_whitespace().next().unwrap_or("");
    matches!(first_word.to_uppercase().as_str(), "SELECT" | "WITH" | "VALUES")
}

/// Um resultado só é editável quando dá para saber de qual linha física cada
/// linha da grade veio: uma única tabela, sem join nem agregação, e com a PK
/// inteira presente no resultado.
///
/// O Postgres resolve isso pelo `table_oid` que vem no protocolo; o SQLite não
/// expõe essa metainformação pelo rusqlite, então a origem sai do parser.
///
/// A grade grava pelo **nome** das colunas do resultado, então cada coluna da
/// tabela tem que aparecer com o próprio nome, e nenhuma expressão com o dela:
/// `nome AS email` gravaria em `email`, e `ref_id AS id`, noutra linha.
fn detect_editable_info(
    conn: &Connection,
    query: &str,
    database: &str,
    result_columns: &[QueryColumnInfo],
) -> Option<EditableInfo> {
    let (table, projection) = single_source_select(query)?;

    let columns = table_columns(conn, &table).ok()?;
    let primary_key_columns = pk_columns(&columns);
    if primary_key_columns.is_empty() {
        return None;
    }

    let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
    if !projection.iter().all(|item| keeps_column_names(item, &names)) {
        return None;
    }

    let primary_key_column_indices: Vec<usize> = primary_key_columns
        .iter()
        .filter_map(|pk| result_columns.iter().position(|c| c.name == *pk))
        .collect();

    // Sem a PK completa no resultado não dá para mirar a linha no UPDATE
    if primary_key_column_indices.len() != primary_key_columns.len() {
        return None;
    }

    Some(EditableInfo {
        schema: database.to_string(),
        table,
        primary_key_columns,
        primary_key_column_indices,
    })
}

/// O item do SELECT preserva os nomes das colunas da tabela (`names`)? Sem
/// distinguir maiúsculas, como o SQLite, menos no nome que vai para a grade.
fn keeps_column_names(item: &SelectItem, names: &[&str]) -> bool {
    let is_column = |name: &str| names.iter().any(|column| column.eq_ignore_ascii_case(name));

    match item {
        SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..) => true,
        // Sem apelido, o nome é o da coluna ou o próprio texto da expressão
        SelectItem::UnnamedExpr(_) => true,
        SelectItem::ExprWithAlias { expr, alias } => {
            let source = match expr {
                Expr::Identifier(ident) => Some(ident),
                Expr::CompoundIdentifier(parts) => parts.last(),
                _ => None,
            };
            match source.filter(|ident| is_column(&ident.value)) {
                Some(ident) => {
                    ident.value.eq_ignore_ascii_case(&alias.value) && names.contains(&alias.value.as_str())
                }
                None => !is_column(&alias.value),
            }
        }
    }
}

/// A única tabela da consulta e o que o SELECT dela projeta.
fn single_source_select(sql: &str) -> Option<(String, Vec<SelectItem>)> {
    let mut statements = Parser::parse_sql(&SQLiteDialect {}, sql).ok()?;

    if statements.len() != 1 {
        return None;
    }

    let SqlStatement::Query(query) = statements.remove(0) else {
        return None;
    };

    if query.with.is_some() {
        return None;
    }

    // UNION/EXCEPT e subquery no corpo não têm uma origem única
    let SetExpr::Select(select) = *query.body else {
        return None;
    };

    let ungrouped = matches!(
        &select.group_by,
        GroupByExpr::Expressions(expressions, modifiers)
            if expressions.is_empty() && modifiers.is_empty()
    );

    if select.distinct.is_some() || select.having.is_some() || !ungrouped {
        return None;
    }

    let [from] = select.from.as_slice() else {
        return None;
    };

    if !from.joins.is_empty() {
        return None;
    }

    let TableFactor::Table {
        name, args: None, ..
    } = &from.relation
    else {
        return None;
    };

    // `banco.tabela` só existe depois de um ATTACH; o nome da tabela é o último
    let table = name.0.last()?.as_ident()?.value.clone();
    Some((table, select.projection))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn single_source_table(sql: &str) -> Option<String> {
        single_source_select(sql).map(|(table, _)| table)
    }

    fn fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO users (name) VALUES ('ana'), ('bia');",
        )
        .unwrap();
        conn
    }

    fn user_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn script_starting_with_a_select_is_refused_without_running_anything() {
        let conn = fixture();

        for options in [
            QueryOptions::default(),
            QueryOptions {
                unlimited: true,
                ..Default::default()
            },
        ] {
            let error = execute_query(
                &conn,
                "SELECT * FROM users; DELETE FROM users",
                options,
                "main",
            )
            .unwrap_err();

            assert!(matches!(error, Error::InvalidQuery(_)), "{error:?}");
        }

        // O `prepare` sozinho mostraria o SELECT e descartaria o DELETE em silêncio
        assert_eq!(user_count(&conn), 2);
    }

    /// Regressão: um comentário de linha depois da query engolia o fechamento
    /// da subquery da paginação, e a query falhava.
    #[test]
    fn comments_around_the_query_do_not_break_pagination() {
        let conn = fixture();

        for query in [
            "select * from users\n-- teste",
            "select * from users -- teste",
            "select * from users; -- teste",
            "-- lista\nselect * from users",
            "select * from users /* fim */ ;",
        ] {
            let options = QueryOptions { limit: 1, count_total: true, ..Default::default() };
            let result = execute_query(&conn, query, options, "main").unwrap_or_else(|e| panic!("{query:?}: {e}"));
            // Paginada (1 de 2) e com o total contado: a subquery fechou
            assert_eq!(result.rows.len(), 1, "{query:?}");
            assert!(result.has_more, "{query:?}");
            assert_eq!(result.total_count, Some(2), "{query:?}");
        }
    }

    #[test]
    fn select_followed_only_by_semicolons_and_comments_still_runs() {
        let conn = fixture();

        // Sem paginação: a subquery do LIMIT não aguenta o `;` nem o comentário
        // que sobram no texto, mas o que se quer aqui é que eles não contem como
        // um segundo statement.
        let result = execute_query(
            &conn,
            "SELECT * FROM users; ; -- fim",
            QueryOptions {
                unlimited: true,
                ..Default::default()
            },
            "main",
        )
        .unwrap();

        assert_eq!(result.row_count, 2);
    }

    #[test]
    fn write_scripts_still_run_whole() {
        let conn = fixture();

        // O segundo comando depende do primeiro: compilar o script inteiro
        // antes de rodar falharia com "no such table".
        execute_query(
            &conn,
            "CREATE TABLE tags (name TEXT); INSERT INTO tags VALUES ('x');
             INSERT INTO users (name) VALUES ('caio');",
            QueryOptions::default(),
            "main",
        )
        .unwrap();

        assert_eq!(user_count(&conn), 3);
        let tags: i64 = conn
            .query_row("SELECT COUNT(*) FROM tags", [], |row| row.get(0))
            .unwrap();
        assert_eq!(tags, 1);
    }

    #[test]
    fn only_select_shaped_queries_are_paginated() {
        assert!(is_wrappable("SELECT * FROM users"));
        assert!(is_wrappable("  with x as (select 1) select * from x"));
        assert!(is_wrappable("VALUES (1), (2)"));
        // PRAGMA devolve linhas, mas não sobrevive dentro de uma subquery
        assert!(!is_wrappable("PRAGMA table_info(users)"));
        assert!(!is_wrappable("INSERT INTO users (name) VALUES ('ana')"));
    }

    #[test]
    fn single_table_select_is_editable() {
        assert_eq!(
            single_source_table("SELECT id, name FROM users WHERE id > 10"),
            Some("users".to_string())
        );
        assert_eq!(
            single_source_table("select * from main.users order by id desc limit 5"),
            Some("users".to_string())
        );
    }

    #[test]
    fn queries_without_a_single_source_row_are_not_editable() {
        // Join: a linha da grade não corresponde a uma linha física só
        assert_eq!(
            single_source_table("SELECT * FROM users u JOIN orders o ON o.user_id = u.id"),
            None
        );
        assert_eq!(single_source_table("SELECT COUNT(*) FROM users GROUP BY age"), None);
        assert_eq!(single_source_table("SELECT DISTINCT name FROM users"), None);
        assert_eq!(
            single_source_table("SELECT * FROM users UNION SELECT * FROM admins"),
            None
        );
        assert_eq!(single_source_table("WITH x AS (SELECT 1) SELECT * FROM x"), None);
        assert_eq!(single_source_table("SELECT 1"), None);
        assert_eq!(single_source_table("DELETE FROM users"), None);
    }
}
