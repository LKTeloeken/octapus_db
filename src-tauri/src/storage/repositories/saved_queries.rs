//! Consultas salvas: texto de editor que o usuário guardou com um nome para
//! reusar. Só o texto e de onde veio — nunca resultado nem credencial.

use parking_lot::Mutex;
use rusqlite::{params, Connection, Row};

use crate::error::{Error, Result};
use crate::models::{SavedQuery, SavedQueryInput};

use super::servers::{db_type_to_string, parse_db_type};

const SELECT_COLUMNS: &str =
    "id, name, query, db_type, server_id, database_name, created_at, updated_at";

/// Todas as consultas salvas, as mexidas por último primeiro.
pub fn get_all(storage: &Mutex<Connection>) -> Result<Vec<SavedQuery>> {
    let conn = storage.lock();
    let mut stmt = conn.prepare(&format!(
        "SELECT {SELECT_COLUMNS} FROM saved_queries ORDER BY updated_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map([], map_row)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| Error::Storage(e.to_string()))
}

pub fn create(storage: &Mutex<Connection>, input: SavedQueryInput) -> Result<SavedQuery> {
    let (name, query) = valid(&input)?;
    let conn = storage.lock();
    conn.query_row(
        &format!(
            "INSERT INTO saved_queries (name, query, db_type, server_id, database_name) \
             VALUES (?1, ?2, ?3, ?4, ?5) RETURNING {SELECT_COLUMNS}"
        ),
        params![
            name,
            query,
            db_type_to_string(&input.db_type),
            input.server_id,
            input.database,
        ],
        map_row,
    )
    .map_err(|e| Error::Storage(e.to_string()))
}

/// Regrava nome, texto e origem; o `updated_at` sobe a consulta na lista.
pub fn update(storage: &Mutex<Connection>, id: i64, input: SavedQueryInput) -> Result<SavedQuery> {
    let (name, query) = valid(&input)?;
    let conn = storage.lock();
    conn.query_row(
        &format!(
            "UPDATE saved_queries \
             SET name = ?1, query = ?2, db_type = ?3, server_id = ?4, database_name = ?5, \
                 updated_at = strftime('%s', 'now') \
             WHERE id = ?6 RETURNING {SELECT_COLUMNS}"
        ),
        params![
            name,
            query,
            db_type_to_string(&input.db_type),
            input.server_id,
            input.database,
            id,
        ],
        map_row,
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => not_found(id),
        _ => Error::Storage(e.to_string()),
    })
}

pub fn delete(storage: &Mutex<Connection>, id: i64) -> Result<()> {
    let conn = storage.lock();
    let affected = conn.execute("DELETE FROM saved_queries WHERE id = ?", [id])?;
    if affected == 0 {
        return Err(not_found(id));
    }
    Ok(())
}

/// Nome aparado e não vazio; o texto vai como está, mas não pode ser vazio.
fn valid(input: &SavedQueryInput) -> Result<(&str, &str)> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(Error::InvalidState(
            "O nome da consulta não pode ficar vazio".into(),
        ));
    }
    if input.query.trim().is_empty() {
        return Err(Error::InvalidState(
            "Não há consulta para salvar: o editor está vazio".into(),
        ));
    }
    Ok((name, &input.query))
}

fn not_found(id: i64) -> Error {
    Error::NotFound(format!("Saved query with id {id} not found"))
}

fn map_row(row: &Row<'_>) -> rusqlite::Result<SavedQuery> {
    Ok(SavedQuery {
        id: row.get(0)?,
        name: row.get(1)?,
        query: row.get(2)?,
        db_type: parse_db_type(row.get::<_, String>(3)?),
        server_id: row.get(4)?,
        database: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::DatabaseType;
    use crate::storage::database::init_storage;

    fn storage() -> Mutex<Connection> {
        Mutex::new(init_storage(":memory:").unwrap())
    }

    fn input(name: &str, query: &str) -> SavedQueryInput {
        SavedQueryInput {
            name: name.into(),
            query: query.into(),
            db_type: DatabaseType::Postgres,
            server_id: None,
            database: Some("app".into()),
        }
    }

    #[test]
    fn creates_lists_updates_and_deletes() {
        let storage = storage();
        let first = create(&storage, input("  Pedidos do dia ", "select 1")).unwrap();
        assert_eq!(first.name, "Pedidos do dia");
        assert_eq!(first.query, "select 1");
        assert_eq!(first.db_type, DatabaseType::Postgres);
        assert_eq!(first.database.as_deref(), Some("app"));

        let second = create(&storage, input("Outra", "select 2")).unwrap();
        let ids: Vec<i64> = get_all(&storage).unwrap().iter().map(|q| q.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&first.id) && ids.contains(&second.id));

        let mut changed = input("Pedidos de hoje", "select 3");
        changed.db_type = DatabaseType::Mongodb;
        let updated = update(&storage, first.id, changed).unwrap();
        assert_eq!(updated.id, first.id);
        assert_eq!(updated.name, "Pedidos de hoje");
        assert_eq!(updated.query, "select 3");
        assert_eq!(updated.db_type, DatabaseType::Mongodb);

        delete(&storage, first.id).unwrap();
        assert_eq!(get_all(&storage).unwrap().len(), 1);
    }

    #[test]
    fn rejects_empty_name_and_empty_query() {
        let storage = storage();
        assert!(matches!(create(&storage, input("  ", "select 1")), Err(Error::InvalidState(_))));
        assert!(matches!(create(&storage, input("x", " \n ")), Err(Error::InvalidState(_))));
    }

    #[test]
    fn missing_id_is_not_found() {
        let storage = storage();
        assert!(matches!(update(&storage, 99, input("x", "select 1")), Err(Error::NotFound(_))));
        assert!(matches!(delete(&storage, 99), Err(Error::NotFound(_))));
    }

    #[test]
    fn deleting_the_server_keeps_the_query() {
        let storage = storage();
        storage
            .lock()
            .execute(
                "INSERT INTO servers (id, name, host, username, password) VALUES (7, 's', 'h', 'u', 'p')",
                [],
            )
            .unwrap();
        let mut with_server = input("x", "select 1");
        with_server.server_id = Some(7);
        let saved = create(&storage, with_server).unwrap();
        assert_eq!(saved.server_id, Some(7));

        storage.lock().execute("DELETE FROM servers WHERE id = 7", []).unwrap();
        let after = get_all(&storage).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].server_id, None);
    }
}
