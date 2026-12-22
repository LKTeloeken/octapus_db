//! Gravação segura no Postgres, contra um banco de verdade: o que é editável,
//! o que é recusado e o que nunca pode ficar gravado pela metade.
//!
//! Requer o Postgres dos e2e (postgres/1234) em localhost:5432, ou na porta de
//! `OCTAPUS_E2E_PG_PORT`:
//! `cargo test --lib postgres::write_safety_e2e -- --ignored`.
//! Cada teste cria e apaga o próprio banco, porque rodam em paralelo.

use std::sync::Arc;
use std::time::Duration;

use super::PostgresAdapter;
use crate::adapters::DatabaseAdapter;
use crate::error::Error;
use crate::models::{
    DatabaseType, EditableInfo, QueryOptions, RowChanges, RowEdit, RowInsert, Server, SortDirection,
    SortSpec, SslMode, TableDataRequest,
};

fn server() -> Server {
    Server {
        id: Some(1),
        name: "e2e".into(),
        db_type: DatabaseType::Postgres,
        host: "localhost".into(),
        port: std::env::var("OCTAPUS_E2E_PG_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .unwrap_or(5432),
        username: "postgres".into(),
        password: "1234".into(),
        default_database: None,
        ssl_mode: SslMode::Disable,
        ssl_root_cert: None,
        connection_uri: None,
        scope_databases: None,
        scope_schemas: None,
        group_id: None,
        assistant_sample_values: false,
        display_timezone: None,
        created_at: 0,
    }
}

/// Banco novo com o `setup` aplicado.
async fn fixture(database: &str, setup: &str) -> Arc<PostgresAdapter> {
    let admin = PostgresAdapter::new(&server(), "postgres").unwrap();
    admin
        .execute_statement(&format!("DROP DATABASE IF EXISTS {database} WITH (FORCE)"))
        .await
        .unwrap();
    admin.execute_statement(&format!("CREATE DATABASE {database}")).await.unwrap();

    let adapter = PostgresAdapter::new(&server(), database).unwrap();
    adapter.execute_query(setup, QueryOptions::default()).await.unwrap();
    Arc::new(adapter)
}

async fn drop_database(database: &str) {
    let admin = PostgresAdapter::new(&server(), "postgres").unwrap();
    admin
        .execute_statement(&format!("DROP DATABASE IF EXISTS {database} WITH (FORCE)"))
        .await
        .unwrap();
}

/// Uma coluna só, em texto (`NULL` vira "∅").
async fn column(adapter: &PostgresAdapter, sql: &str) -> Vec<String> {
    adapter
        .execute_query(sql, QueryOptions::default())
        .await
        .unwrap()
        .rows
        .into_iter()
        .map(|mut row| row.remove(0).unwrap_or_else(|| "∅".into()))
        .collect()
}

fn editable(table: &str) -> EditableInfo {
    EditableInfo {
        schema: "public".into(),
        table: table.into(),
        primary_key_columns: vec!["id".into()],
        primary_key_column_indices: vec![0],
    }
}

fn edit(id: &str, column: &str, value: &str) -> RowEdit {
    RowEdit {
        pk_values: vec![Some(id.into())],
        changes: vec![(column.into(), Some(value.into()))],
    }
}

fn insert(values: &[(&str, &str)]) -> RowInsert {
    RowInsert {
        values: values
            .iter()
            .map(|(column, value)| (column.to_string(), Some(value.to_string())))
            .collect(),
    }
}

// ── 1. Só é editável o que grava na linha e na coluna mostradas ──────────────

#[tokio::test]
#[ignore = "requires local postgres (postgres/1234)"]
async fn e2e_only_faithful_results_are_editable() {
    let database = "octapus_e2e_ws_editable";
    let adapter = fixture(
        database,
        "CREATE TABLE t (id int PRIMARY KEY, ref_id int, nome text, email text);
         INSERT INTO t VALUES (1, 2, 'Ana', 'a@x'), (2, 1, 'Bia', 'b@x');
         CREATE TABLE clientes (id int PRIMARY KEY, nome text);
         INSERT INTO clientes VALUES (1, 'Zeca');
         CREATE TABLE pedidos (id int PRIMARY KEY, cliente_id int, total numeric);
         INSERT INTO pedidos VALUES (10, 1, 5);
         CREATE SCHEMA outro;
         CREATE TABLE outro.t (id int PRIMARY KEY, nome text);
         INSERT INTO outro.t VALUES (1, 'Outra Ana');",
    )
    .await;

    let mut wrong = Vec::new();
    for (sql, expected) in [
        // Coluna trocada de nome: a edição cairia noutra coluna
        ("SELECT id, nome AS email FROM t", None),
        ("SELECT id, nome AS apelido FROM t", None),
        // A PK exibida é outra coluna: a edição cairia noutra linha
        ("SELECT nome, ref_id AS id FROM t", None),
        ("SELECT x.id, x.nome FROM (SELECT ref_id AS id, nome FROM t) x", None),
        ("SELECT x.id, x.nome FROM t AS x (ref, id, nome, email)", None),
        // Expressão com nome de coluna: gravaria o valor calculado
        ("SELECT id, upper(nome) AS nome FROM t", None),
        ("SELECT id, NULL AS email FROM t", None),
        // Self-join: a mesma tabela duas vezes, com linhas diferentes
        ("SELECT a.id, b.nome FROM t a JOIN t b ON b.id = a.ref_id", None),
        ("SELECT a.id, b.nome FROM t a, public.t b WHERE b.id = a.ref_id", None),
        ("SELECT a.id, b.nome FROM t a JOIN ONLY t ON true JOIN t b ON b.id = a.ref_id", None),
        ("SELECT a.id, b.nome FROM (t a JOIN T b ON b.id = a.ref_id)", None),
        ("SELECT a.id, b.nome FROM t a JOIN (SELECT * FROM t) b ON b.id = a.ref_id", None),
        ("WITH x AS (SELECT * FROM t) SELECT a.id, b.nome FROM x a JOIN x b ON b.id = a.ref_id", None),
        ("WITH x AS (SELECT * FROM t) SELECT a.id, b.nome FROM x a JOIN t b ON b.id = a.ref_id", None),
        ("SELECT a.id, b.nome FROM t a, LATERAL (SELECT * FROM t WHERE t.id = a.ref_id) b", None),
        // Já não eram, e continuam não sendo
        ("SELECT p.id, c.nome FROM pedidos p JOIN clientes c ON c.id = p.cliente_id", None),
        ("SELECT nome FROM t", None),
        ("SELECT id, nome FROM t UNION SELECT id, nome FROM clientes", None),
        // Fiéis à tabela: seguem editáveis
        ("SELECT * FROM t", Some("t")),
        ("TABLE t", Some("t")),
        ("SELECT ctid, x, x.* FROM t x", Some("t")),
        ("SELECT id, nome FROM t", Some("t")),
        ("SELECT nome, id FROM public.t AS x WHERE id > 0 ORDER BY id", Some("t")),
        ("SELECT id, nome, upper(nome) AS maiusculo, count(*) OVER () FROM t", Some("t")),
        ("SELECT p.* FROM pedidos p JOIN clientes c ON c.id = p.cliente_id", Some("pedidos")),
        ("WITH x AS (SELECT * FROM t) SELECT id, nome FROM x", Some("t")),
        ("SELECT * FROM (SELECT id, nome FROM t) x", Some("t")),
        // A tabela só volta no filtro: cada linha ainda é uma linha dela
        ("SELECT * FROM t WHERE nome IN (SELECT nome FROM t GROUP BY nome)", Some("t")),
        // Mesmo nome, em outro schema: é outra tabela
        ("SELECT a.* FROM public.t a JOIN outro.t b ON b.id = a.id", Some("t")),
    ] {
        let result = adapter
            .execute_query(sql, QueryOptions::default())
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        assert!(!result.rows.is_empty(), "{sql}: sem linhas, o caso não prova nada");
        let found = result.editable_info.map(|info| info.table);
        if found.as_deref() != expected {
            wrong.push(format!("{sql}\n    esperado {expected:?}, veio {found:?}"));
        }
    }
    drop(adapter);
    drop_database(database).await;
    assert!(wrong.is_empty(), "editabilidade errada em:\n{}", wrong.join("\n"));
}

// ── 2. Valor que não cabe é recusado, nunca cortado ──────────────────────────

#[tokio::test]
#[ignore = "requires local postgres (postgres/1234)"]
async fn e2e_values_that_do_not_fit_are_refused() {
    let database = "octapus_e2e_ws_truncate";
    let adapter = fixture(
        database,
        "CREATE DOMAIN curto AS varchar(10);
         CREATE DOMAIN mais_curto AS curto CHECK (VALUE <> 'proibido');
         CREATE TABLE t (
             id int PRIMARY KEY, v varchar(10), c char(5), b bit(4), vb varbit(4), d curto, dd mais_curto,
             va varchar(10)[], ca char(5)[], ba bit(4)[], n numeric(5,2), ts timestamp(0), txt text);
         INSERT INTO t (id, v) VALUES (1, 'original');",
    )
    .await;
    let info = editable("t");

    let mut accepted = Vec::new();
    for (column_name, value) in [
        ("v", "12345678901234567890"),
        ("c", "1234567"),
        ("b", "101011"),
        ("b", "10"),
        ("vb", "101011"),
        ("d", "12345678901234567890"),
        ("dd", "12345678901234567890"),
        ("dd", "proibido"),
        ("va", "{ok,12345678901234567890}"),
        ("ca", "{ok,1234567}"),
        ("ba", "{1010,101011}"),
        ("n", "123456"),
    ] {
        let update = adapter.apply_row_edits(&info, vec![edit("1", column_name, value)]).await;
        if update.is_ok() {
            accepted.push(format!("UPDATE {column_name} = {value}"));
        }
        let new_row = insert(&[("id", "2"), (column_name, value)]);
        if adapter.insert_rows(&info, vec![new_row]).await.is_ok() {
            accepted.push(format!("INSERT {column_name} = {value}"));
            adapter.delete_rows(&info, vec![vec![Some("2".into())]]).await.unwrap();
        }
    }
    assert!(accepted.is_empty(), "gravados sem erro: {accepted:#?}");

    // A mensagem é a do banco, e a linha ficou como estava
    let error = adapter
        .apply_row_edits(&info, vec![edit("1", "v", "12345678901234567890")])
        .await
        .unwrap_err();
    assert!(error.to_string().contains("value too long for type character varying(10)"), "{error}");
    assert_eq!(column(&adapter, "SELECT v FROM t").await, ["original"]);
    assert_eq!(column(&adapter, "SELECT count(*) FROM t").await, ["1"]);

    // O que cabe continua valendo, em cada tipo
    for (column_name, value, stored) in [
        ("v", "1234567890", "1234567890"),
        ("c", "12", "12   "),
        ("b", "1010", "1010"),
        ("vb", "101", "101"),
        ("d", "1234567890", "1234567890"),
        ("dd", "permitido", "permitido"),
        ("va", "{a,1234567890}", "{a,1234567890}"),
        ("ca", "{ab}", "{\"ab   \"}"),
        ("ba", "{1010,0101}", "{1010,0101}"),
        ("n", "123.456", "123.46"),
        ("ts", "2026-01-02 03:04:05.6", "2026-01-02 03:04:06"),
        ("txt", "um texto bem mais longo que dez", "um texto bem mais longo que dez"),
    ] {
        adapter
            .apply_row_edits(&info, vec![edit("1", column_name, value)])
            .await
            .unwrap_or_else(|e| panic!("{column_name} = {value}: {e}"));
        assert_eq!(column(&adapter, &format!("SELECT {column_name} FROM t")).await, [stored], "{column_name}");
    }

    drop(adapter);
    drop_database(database).await;
}

/// A PK com tamanho também passa pelo cast: a linha certa tem que ser achada.
#[tokio::test]
#[ignore = "requires local postgres (postgres/1234)"]
async fn e2e_rows_are_found_by_sized_primary_keys() {
    let database = "octapus_e2e_ws_sized_pk";
    let adapter = fixture(
        database,
        "CREATE DOMAIN codigo AS varchar(4);
         CREATE TABLE pv (id varchar(4) PRIMARY KEY, nome text);
         CREATE TABLE pc (id char(4) PRIMARY KEY, nome text);
         CREATE TABLE pb (id bit(4) PRIMARY KEY, nome text);
         CREATE TABLE pd (id codigo PRIMARY KEY, nome text);
         INSERT INTO pv VALUES ('ab', 'x'), ('abcd', 'x');
         INSERT INTO pc VALUES ('ab', 'x'), ('abcd', 'x');
         INSERT INTO pb VALUES ('1010', 'x'), ('1000', 'x');
         INSERT INTO pd VALUES ('ab', 'x'), ('abcd', 'x');",
    )
    .await;

    for (table, id) in [("pv", "ab"), ("pc", "ab  "), ("pb", "1010"), ("pd", "ab")] {
        let result = adapter.apply_row_edits(&editable(table), vec![edit(id, "nome", "novo")]).await.unwrap();
        assert_eq!(result.affected_rows, 1, "{table}");
        assert_eq!(
            column(&adapter, &format!("SELECT id::text FROM {table} WHERE nome = 'novo'")).await,
            [id.trim_end()],
            "{table}"
        );
    }

    drop(adapter);
    drop_database(database).await;
}

// ── 3. Transação aberta não sobrevive à execução ─────────────────────────────

/// Conexões deste banco paradas dentro de uma transação.
async fn idle_in_transaction(database: &str) -> Vec<String> {
    let admin = PostgresAdapter::new(&server(), "postgres").unwrap();
    column(
        &admin,
        &format!(
            "SELECT query FROM pg_stat_activity \
             WHERE datname = '{database}' AND state LIKE 'idle in transaction%'"
        ),
    )
    .await
}

const ACCOUNTS: &str = "CREATE TABLE t (id int PRIMARY KEY, nome text);
                        INSERT INTO t VALUES (1, 'original');";

#[tokio::test]
#[ignore = "requires local postgres (postgres/1234)"]
async fn e2e_a_transaction_left_open_is_undone_with_an_error() {
    let database = "octapus_e2e_ws_tx_open";
    let adapter = fixture(database, ACCOUNTS).await;

    for sql in [
        "BEGIN",
        "begin;",
        "START TRANSACTION",
        "-- abre\n/* x */ Begin Isolation Level Serializable",
        "BEGIN; UPDATE t SET nome = 'solto' WHERE id = 1",
        "BEGIN; UPDATE t SET nome = 'solto' WHERE id = 1; SELECT * FROM t",
        "BEGIN; UPDATE t SET nome = 'original' WHERE id = 1; COMMIT AND CHAIN",
        "BEGIN; ROLLBACK; BEGIN; UPDATE t SET nome = 'solto' WHERE id = 1",
    ] {
        for schema in [None, Some("public".to_string())] {
            let options = QueryOptions { schema, ..Default::default() };
            let error = match adapter.execute_query(sql, options).await {
                Ok(_) => panic!("{sql:?} deixou a transação aberta e disse que deu certo"),
                Err(error) => error.to_string(),
            };
            assert!(error.contains("BEGIN") && error.contains("de uma vez só"), "{sql:?}: {error}");
            assert_eq!(idle_in_transaction(database).await, Vec::<String>::new(), "{sql:?}");
            assert_eq!(column(&adapter, "SELECT nome FROM t").await, ["original"], "{sql:?}");
        }
    }

    let error = adapter.execute_statement("BEGIN").await.unwrap_err().to_string();
    assert!(error.contains("de uma vez só"), "{error}");
    assert_eq!(idle_in_transaction(database).await, Vec::<String>::new());

    // Nada disso mexeu no search_path das conexões que voltaram ao pool
    assert_eq!(column(&adapter, "SHOW search_path").await, ["\"$user\", public"]);

    drop(adapter);
    drop_database(database).await;
}

#[tokio::test]
#[ignore = "requires local postgres (postgres/1234)"]
async fn e2e_a_whole_transaction_in_one_run_still_works() {
    let database = "octapus_e2e_ws_tx_whole";
    let adapter = fixture(database, ACCOUNTS).await;

    for (sql, nome) in [
        ("BEGIN; UPDATE t SET nome = 'gravado' WHERE id = 1; COMMIT;", "gravado"),
        ("BEGIN; UPDATE t SET nome = 'desfeito' WHERE id = 1; ROLLBACK", "gravado"),
        ("START TRANSACTION; UPDATE t SET nome = 'outro' WHERE id = 1; END", "outro"),
        ("DO $$ BEGIN UPDATE t SET nome = 'bloco' WHERE id = 1; END $$", "bloco"),
        ("UPDATE t SET nome = 'begin' WHERE id = 1", "begin"),
    ] {
        adapter
            .execute_query(sql, QueryOptions::default())
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        assert_eq!(column(&adapter, "SELECT nome FROM t").await, [nome], "{sql}");
        assert_eq!(idle_in_transaction(database).await, Vec::<String>::new(), "{sql}");
    }

    drop(adapter);
    drop_database(database).await;
}

#[tokio::test]
#[ignore = "requires local postgres (postgres/1234)"]
async fn e2e_failed_cancelled_or_abandoned_transactions_do_not_leak() {
    let database = "octapus_e2e_ws_tx_fail";
    let adapter = fixture(database, ACCOUNTS).await;

    // Erro no meio: vale o erro do banco, e a conexão volta limpa (com o
    // search_path de sempre, que não dá para restaurar numa transação abortada)
    let error = adapter
        .execute_query(
            "BEGIN; UPDATE t SET nome = 'solto' WHERE id = 1; SELECT 1/0; COMMIT",
            QueryOptions { schema: Some("pg_catalog".into()), ..Default::default() },
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("division by zero"), "{error}");
    assert_eq!(idle_in_transaction(database).await, Vec::<String>::new());
    assert_eq!(column(&adapter, "SHOW search_path").await, ["\"$user\", public"]);
    assert_eq!(column(&adapter, "SELECT nome FROM t").await, ["original"]);

    let sleepy = "BEGIN; UPDATE t SET nome = 'solto' WHERE id = 1; SELECT pg_sleep(30); COMMIT";
    let run = |query_id: &str| {
        let runner = Arc::clone(&adapter);
        let options = QueryOptions { query_id: Some(query_id.into()), ..Default::default() };
        tokio::spawn(async move { runner.execute_query(sleepy, options).await })
    };

    // Cancelada pelo app
    let cancelled = run("cancelada");
    tokio::time::sleep(Duration::from_millis(700)).await;
    adapter.cancel_query("cancelada").await.unwrap();
    let error = cancelled.await.unwrap().unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error}");
    assert_eq!(idle_in_transaction(database).await, Vec::<String>::new());
    assert_eq!(column(&adapter, "SELECT nome FROM t").await, ["original"]);

    // Abandonada no meio (a tarefa some sem terminar): a conexão não volta
    let size_before = adapter.pool_stats().unwrap().size;
    let abandoned = run("abandonada");
    tokio::time::sleep(Duration::from_millis(700)).await;
    abandoned.abort();
    assert!(abandoned.await.unwrap_err().is_cancelled());
    assert!(
        adapter.pool_stats().unwrap().size < size_before.max(1),
        "a conexão no meio da transação voltou ao pool"
    );

    drop(adapter);
    drop_database(database).await;
}

// ── 4. Salvar que não acha a linha é erro, e desfaz tudo ─────────────────────

#[tokio::test]
#[ignore = "requires local postgres (postgres/1234)"]
async fn e2e_saving_a_row_that_is_gone_undoes_everything() {
    let database = "octapus_e2e_ws_missing";
    let adapter = fixture(
        database,
        "CREATE TABLE t (id int PRIMARY KEY, nome text);
         INSERT INTO t VALUES (1, 'Ana'), (2, 'Bia');
         CREATE TABLE pai (id int PRIMARY KEY, nome text);
         CREATE TABLE filha () INHERITS (pai);
         INSERT INTO pai VALUES (1, 'pai');
         INSERT INTO filha VALUES (1, 'filha');",
    )
    .await;
    let info = editable("t");
    let snapshot = "SELECT id || nome FROM t ORDER BY id";

    for changes in [
        // A linha 9 foi removida por outra pessoa
        RowChanges { edits: vec![edit("1", "nome", "x"), edit("9", "nome", "x")], ..Default::default() },
        RowChanges { deletes: vec![vec![Some("1".into())], vec![Some("9".into())]], ..Default::default() },
        RowChanges {
            deletes: vec![vec![Some("1".into())]],
            inserts: vec![insert(&[("id", "3"), ("nome", "Caio")])],
            edits: vec![edit("9", "nome", "x")],
        },
    ] {
        let error = match adapter.save_row_changes(&info, changes.clone()).await {
            Ok(result) => panic!("disse que salvou ({} linhas): {changes:?}", result.affected_rows),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("Nada foi gravado") && error.contains("ecarregue"), "{error}");
        assert_eq!(column(&adapter, snapshot).await, ["1Ana", "2Bia"]);
    }

    // Mais de uma linha (herança: o UPDATE no pai alcança a filha) também não
    let error = adapter
        .apply_row_edits(&editable("pai"), vec![edit("1", "nome", "x")])
        .await
        .expect_err("gravou em duas linhas");
    assert!(error.to_string().contains("Nada foi gravado"), "{error}");
    assert_eq!(column(&adapter, "SELECT nome FROM pai ORDER BY 1").await, ["filha", "pai"]);

    // E a linha que existe grava
    let saved = adapter.apply_row_edits(&info, vec![edit("1", "nome", "Ana 2")]).await.unwrap();
    assert_eq!(saved.affected_rows, 1);
    assert_eq!(column(&adapter, snapshot).await, ["1Ana 2", "2Bia"]);

    drop(adapter);
    drop_database(database).await;
}

// ── 5. Páginas não repetem nem pulam linhas ──────────────────────────────────

#[tokio::test]
#[ignore = "requires local postgres (postgres/1234)"]
async fn e2e_pages_sorted_by_a_repeated_value_cover_every_row_once() {
    let database = "octapus_e2e_ws_pages";
    let adapter = fixture(
        database,
        "CREATE TABLE t (id int PRIMARY KEY, ativo boolean);
         INSERT INTO t SELECT i, i % 2 = 0 FROM generate_series(1, 5000) i;",
    )
    .await;

    let mut ids = Vec::new();
    for page in 0..10 {
        let result = adapter
            .fetch_table_data(TableDataRequest {
                schema: None,
                table: "t".into(),
                where_expr: None,
                sort: vec![SortSpec { column: "ativo".into(), direction: SortDirection::Asc }],
                limit: 500,
                offset: page * 500,
                count_total: false,
                unlimited: false,
            })
            .await
            .unwrap();
        ids.extend(result.rows.into_iter().map(|mut row| row.remove(0).unwrap()));
    }
    assert_eq!(ids.len(), 5000);
    let distinct: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(distinct.len(), 5000, "{} linhas repetidas", 5000 - distinct.len());

    drop(adapter);
    drop_database(database).await;
}
