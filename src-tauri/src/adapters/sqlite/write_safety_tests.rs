//! Gravação segura no SQLite: o que é editável, a linha certa pela PK e as
//! páginas sem repetição. Banco em memória, nada a instalar.

use rusqlite::Connection;

use super::{browse, executor};
use crate::models::{
    EditableInfo, QueryOptions, RowChanges, RowEdit, RowInsert, SortDirection, SortSpec, TableDataRequest,
};

fn open(schema: &str) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(schema).unwrap();
    conn
}

fn editable(table: &str) -> EditableInfo {
    EditableInfo {
        schema: "main".into(),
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

/// A tabela inteira, uma linha por texto (`1|Ana`).
fn dump(conn: &Connection, sql: &str) -> Vec<String> {
    executor::execute_query(conn, sql, QueryOptions::default(), "main")
        .unwrap()
        .rows
        .into_iter()
        .map(|row| row.into_iter().map(|cell| cell.unwrap_or("∅".into())).collect::<Vec<_>>().join("|"))
        .collect()
}

// ── 1. Só é editável o que grava na linha e na coluna mostradas ──────────────

#[test]
fn only_faithful_results_are_editable() {
    let conn = open(
        "CREATE TABLE t (id INTEGER PRIMARY KEY, ref_id INTEGER, nome TEXT, email TEXT);
         INSERT INTO t VALUES (1, 2, 'Ana', 'a@x'), (2, 1, 'Bia', 'b@x');",
    );

    let mut wrong = Vec::new();
    for (sql, expected) in [
        ("SELECT id, nome AS email FROM t", false),
        ("SELECT id, nome AS apelido FROM t", false),
        ("SELECT id, nome AS NOME FROM t", false),
        ("SELECT nome, ref_id AS id FROM t", false),
        ("SELECT nome, ref_id id FROM t", false),
        ("SELECT id, upper(nome) AS nome FROM t", false),
        ("SELECT id, upper(nome) AS \"nome\" FROM t", false),
        ("SELECT id, NULL AS email FROM t", false),
        ("SELECT *, ref_id AS id FROM t", false),
        ("SELECT a.id, b.nome FROM t a JOIN t b ON b.id = a.ref_id", false),
        ("SELECT nome FROM t", false),
        ("SELECT * FROM t", true),
        ("SELECT x.* FROM t x", true),
        ("SELECT id, nome FROM t", true),
        ("SELECT id, x.nome, [email], `ref_id` FROM main.t AS x", true),
        ("SELECT id AS id, nome AS nome FROM t", true),
        ("SELECT id, nome, upper(nome) AS maiusculo, length(nome) FROM t", true),
    ] {
        for unlimited in [false, true] {
            let options = QueryOptions { unlimited, ..Default::default() };
            let result =
                executor::execute_query(&conn, sql, options, "main").unwrap_or_else(|e| panic!("{sql}: {e}"));
            if result.editable_info.is_some() != expected {
                wrong.push(format!("{sql} (unlimited: {unlimited}) — esperado {expected}"));
            }
        }
    }
    assert!(wrong.is_empty(), "editabilidade errada em:\n{}", wrong.join("\n"));
}

// ── 4. Salvar que não acha a linha é erro, e desfaz tudo ─────────────────────

#[test]
fn saving_a_row_that_is_gone_undoes_everything() {
    let mut conn = open(
        "CREATE TABLE t (id INTEGER PRIMARY KEY, nome TEXT);
         INSERT INTO t VALUES (1, 'Ana'), (2, 'Bia');",
    );

    for changes in [
        RowChanges { edits: vec![edit("1", "nome", "x"), edit("9", "nome", "x")], ..Default::default() },
        RowChanges { deletes: vec![vec![Some("1".into())], vec![Some("9".into())]], ..Default::default() },
        RowChanges {
            deletes: vec![vec![Some("1".into())]],
            inserts: vec![RowInsert { values: vec![("id".into(), Some("3".into()))] }],
            edits: vec![edit("9", "nome", "x")],
        },
    ] {
        let error = match executor::save_row_changes(&mut conn, &editable("t"), changes.clone()) {
            Ok(result) => panic!("disse que salvou ({} linhas): {changes:?}", result.affected_rows),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("Nada foi gravado") && error.contains("ecarregue"), "{error}");
        assert_eq!(dump(&conn, "SELECT * FROM t"), ["1|Ana", "2|Bia"]);
    }
}

/// Coluna sem tipo declarado guarda o valor como veio: a PK `5` pode ser um
/// inteiro, um texto, um real ou um blob, e a grade mostra todos como texto.
#[test]
fn rows_are_found_by_an_untyped_primary_key() {
    let mut conn = open(
        "CREATE TABLE u (id PRIMARY KEY, nome TEXT);
         INSERT INTO u VALUES (5, 'inteiro'), ('abc', 'texto'), (1.5, 'real'), (x'0aff', 'blob'), ('07', 'zero');",
    );
    let info = editable("u");

    for (id, before) in [("5", "inteiro"), ("abc", "texto"), ("1.5", "real"), ("x'0aff'", "blob"), ("07", "zero")] {
        let result = executor::apply_row_edits(&mut conn, &info, vec![edit(id, "nome", "novo")])
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(result.affected_rows, 1, "{id}");
        assert_eq!(dump(&conn, "SELECT count(*) FROM u WHERE nome = 'novo'"), ["1"], "{id}");
        assert_eq!(dump(&conn, &format!("SELECT count(*) FROM u WHERE nome = '{before}'")), ["0"], "{id}");
        executor::delete_rows(&mut conn, &info, vec![vec![Some(id.into())]]).unwrap();
    }
    assert_eq!(dump(&conn, "SELECT count(*) FROM u"), ["0"]);

    // O inteiro 5 e o texto '5' aparecem iguais na grade: sem saber qual, não grava
    conn.execute_batch("INSERT INTO u VALUES (5, 'inteiro'), ('5', 'texto')").unwrap();
    let error = executor::apply_row_edits(&mut conn, &info, vec![edit("5", "nome", "x")]).unwrap_err();
    assert!(error.to_string().contains("Nada foi gravado"), "{error}");
    assert_eq!(dump(&conn, "SELECT nome FROM u"), ["inteiro", "texto"]);
}

/// A PK é procurada como está gravada: `true` numa coluna BOOLEAN é o texto,
/// não a linha de chave 1.
#[test]
fn a_text_primary_key_never_matches_another_row() {
    let mut conn = open(
        "CREATE TABLE b (id BOOLEAN PRIMARY KEY, nome TEXT);
         INSERT INTO b VALUES (1, 'um'), ('true', 'texto');",
    );
    executor::apply_row_edits(&mut conn, &editable("b"), vec![edit("true", "nome", "novo")]).unwrap();
    assert_eq!(dump(&conn, "SELECT id, nome FROM b ORDER BY rowid"), ["1|um", "true|novo"]);
}

// ── 5. Páginas não repetem nem pulam linhas ──────────────────────────────────

/// No SQLite o empate costuma sair na ordem do índice usado; o que garante a
/// página estável é o desempate pela PK na consulta.
#[test]
fn rows_with_the_same_sort_value_are_ordered_by_the_primary_key() {
    let conn = open(
        "CREATE TABLE t (id INTEGER PRIMARY KEY, ativo INTEGER);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100)
         INSERT INTO t SELECT i, i % 2 FROM n;",
    );
    let request = |offset| TableDataRequest {
        schema: None,
        table: "t".into(),
        where_expr: None,
        sort: vec![SortSpec { column: "ativo".into(), direction: SortDirection::Asc }],
        limit: 10,
        offset,
        count_total: false,
        unlimited: false,
    };
    let ids: Vec<i64> = (0..10)
        .flat_map(|page| browse::fetch_table_data(&conn, request(page * 10), "main").unwrap().rows)
        .map(|row| row[0].as_deref().unwrap().parse().unwrap())
        .collect();

    // Os pares (0) e depois os ímpares (1), cada grupo pela PK, como na ordem padrão
    let expected: Vec<i64> = (1..=50).rev().map(|i| i * 2).chain((1..=50).rev().map(|i| i * 2 - 1)).collect();
    assert_eq!(ids, expected);
}
