use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use rusqlite::{params, Connection, Row};

use crate::error::{Error, Result};
use crate::models::{AdapterCapabilities, DatabaseType, Server, ServerInput, SslMode};
use crate::storage::{secrets, vault};

const SELECT_COLUMNS: &str = "id, name, db_type, host, port, username, password, \
                              default_database, ssl_mode, connection_uri, created_at, \
                              scope_databases, scope_schemas, group_id, ssl_root_cert, \
                              assistant_sample_values, display_timezone";

/// Get all servers (metadata only). The UI never displays passwords, so the
/// stored ciphertext is never decrypted nor returned here.
pub fn get_all(storage: &Mutex<Connection>) -> Result<Vec<Server>> {
    let conn = storage.lock();

    let mut stmt = conn.prepare(&format!(
        "SELECT {SELECT_COLUMNS} FROM servers ORDER BY name ASC"
    ))?;

    let rows = stmt.query_map([], map_row)?;
    let mut servers = rows
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| Error::Storage(e.to_string()))?;

    // Never expose the stored ciphertext.
    for server in &mut servers {
        server.password.clear();
    }

    Ok(servers)
}

/// Get a server by ID with its **decrypted** password (needed to open a pool).
/// Prefer [`get_by_id_meta`] when only metadata is required.
pub fn get_by_id(storage: &Mutex<Connection>, id: i64) -> Result<Server> {
    let conn = storage.lock();
    let mut server = select_one(&conn, id)?;
    decrypt_password(&conn, &mut server);
    Ok(server)
}

/// Get a server by ID without decrypting the password — use it for metadata-only
/// needs (db type, default database). The `password` field comes back empty.
pub fn get_by_id_meta(storage: &Mutex<Connection>, id: i64) -> Result<Server> {
    let conn = storage.lock();
    let mut server = select_one(&conn, id)?;
    server.password.clear();
    Ok(server)
}

fn select_one(conn: &Connection, id: i64) -> Result<Server> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SELECT_COLUMNS} FROM servers WHERE id = ?"
    ))?;

    stmt.query_row([id], map_row).map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => {
            Error::NotFound(format!("Server with id {} not found", id))
        }
        _ => Error::Storage(e.to_string()),
    })
}

/// Create a new server. The password is encrypted into the vault before being
/// stored — the SQLite column only ever holds ciphertext.
pub fn create(storage: &Mutex<Connection>, input: ServerInput) -> Result<Server> {
    let conn = storage.lock();

    let created_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| Error::Storage(e.to_string()))?
        .as_secs() as i64;

    let db_type_str = db_type_to_string(&input.db_type);
    let ssl = SslColumns::from_input(&input);
    let sample_values = sample_values(&input);
    let timezone = input.session_timezone();
    let password = input.password.unwrap_or_default();
    let encrypted = vault::encrypt(&password)?;

    let mut stmt = conn.prepare(&format!(
        "INSERT INTO servers (name, db_type, host, port, username, password, \
                              default_database, ssl_enabled, connection_uri, created_at, \
                              scope_databases, scope_schemas, group_id, ssl_mode, ssl_root_cert, \
                              assistant_sample_values, display_timezone) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17) \
         RETURNING {SELECT_COLUMNS}"
    ))?;

    let mut server = stmt
        .query_row(
            params![
                input.name,
                db_type_str,
                input.host,
                input.port,
                input.username,
                encrypted,
                input.default_database,
                ssl.enabled,
                input.connection_uri,
                created_at,
                blank_to_none(input.scope_databases),
                blank_to_none(input.scope_schemas),
                input.group_id,
                ssl.mode,
                ssl.root_cert,
                sample_values,
                timezone,
            ],
            map_row,
        )
        .map_err(|e| Error::Storage(e.to_string()))?;

    // Keep the plaintext in the returned value for immediate use.
    server.password = password;

    Ok(server)
}

/// Update an existing server. The password is encrypted into the vault before
/// being stored; `None` keeps the stored one (the form never gets it back, so
/// renaming a server must not ask for it again).
pub fn update(storage: &Mutex<Connection>, id: i64, input: ServerInput) -> Result<Server> {
    let conn = storage.lock();

    let db_type_str = db_type_to_string(&input.db_type);
    let ssl = SslColumns::from_input(&input);
    let sample_values = sample_values(&input);
    let timezone = input.session_timezone();
    let encrypted = input.password.as_deref().map(vault::encrypt).transpose()?;

    let mut stmt = conn.prepare(&format!(
        "UPDATE servers \
         SET name = ?1, db_type = ?2, host = ?3, port = ?4, username = ?5, \
             password = COALESCE(?6, password), default_database = ?7, ssl_enabled = ?8, connection_uri = ?9, \
             scope_databases = ?11, scope_schemas = ?12, group_id = ?13, \
             ssl_mode = ?14, ssl_root_cert = ?15, assistant_sample_values = ?16, \
             display_timezone = ?17 \
         WHERE id = ?10 \
         RETURNING {SELECT_COLUMNS}"
    ))?;

    let mut server = stmt
        .query_row(
            params![
                input.name,
                db_type_str,
                input.host,
                input.port,
                input.username,
                encrypted,
                input.default_database,
                ssl.enabled,
                input.connection_uri,
                id,
                blank_to_none(input.scope_databases),
                blank_to_none(input.scope_schemas),
                input.group_id,
                ssl.mode,
                ssl.root_cert,
                sample_values,
                timezone,
            ],
            map_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                Error::NotFound(format!("Server with id {} not found", id))
            }
            _ => Error::Storage(e.to_string()),
        })?;

    // Nunca o texto cifrado: a senha nova, ou nada quando a salva ficou
    server.password = input.password.unwrap_or_default();

    Ok(server)
}

/// Move o servidor para um grupo (`None` = fora de grupo). Só toca a coluna do
/// grupo: a senha não é decifrada nem regravada.
pub fn set_group(storage: &Mutex<Connection>, id: i64, group_id: Option<i64>) -> Result<()> {
    let conn = storage.lock();

    let affected = conn
        .execute(
            "UPDATE servers SET group_id = ?1 WHERE id = ?2",
            params![group_id, id],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(err, _)
                if err.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Error::NotFound(format!("Group with id {} not found", group_id.unwrap_or_default()))
            }
            _ => Error::Storage(e.to_string()),
        })?;

    if affected == 0 {
        return Err(Error::NotFound(format!("Server with id {} not found", id)));
    }

    Ok(())
}

/// Delete a server. The encrypted secret lives in the row, so it goes away with
/// it; we also drop any legacy keychain entry best-effort.
pub fn delete(storage: &Mutex<Connection>, id: i64) -> Result<()> {
    let conn = storage.lock();

    let affected = conn.execute("DELETE FROM servers WHERE id = ?", [id])?;

    if affected == 0 {
        return Err(Error::NotFound(format!("Server with id {} not found", id)));
    }

    secrets::delete_password(id);

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────────────────────

fn map_row(row: &Row<'_>) -> rusqlite::Result<Server> {
    Ok(Server {
        id: Some(row.get(0)?),
        name: row.get(1)?,
        db_type: parse_db_type(row.get::<_, String>(2)?),
        host: row.get(3)?,
        port: row.get(4)?,
        username: row.get(5)?,
        password: row.get(6)?,
        default_database: row.get(7)?,
        ssl_mode: row
            .get::<_, Option<String>>(8)?
            .as_deref()
            .and_then(SslMode::parse)
            .unwrap_or_default(),
        ssl_root_cert: row.get(14)?,
        connection_uri: row.get(9)?,
        created_at: row.get(10)?,
        scope_databases: row.get(11)?,
        scope_schemas: row.get(12)?,
        group_id: row.get(13)?,
        assistant_sample_values: row.get(15)?,
        display_timezone: row.get(16)?,
    })
}

/// Os valores de exemplo ao assistente só ficam ligados no banco que os manda
/// (capabilities); nos outros, gravam desligados.
fn sample_values(input: &ServerInput) -> bool {
    input.assistant_sample_values
        && AdapterCapabilities::for_db_type(input.db_type).is_some_and(|caps| caps.assistant_sample_values)
}

/// O TLS como vai para as colunas: o modo ajustado ao banco, a CA só quando
/// o modo verifica, e o `ssl_enabled` em par (lido por versões anteriores).
struct SslColumns {
    mode: &'static str,
    root_cert: Option<String>,
    enabled: i32,
}

impl SslColumns {
    fn from_input(input: &ServerInput) -> Self {
        let mode = input.ssl_mode.unwrap_or_default().for_db_type(input.db_type);
        let root_cert = blank_to_none(input.ssl_root_cert.clone()).filter(|_| mode.verifies());
        Self {
            mode: mode.as_str(),
            root_cert,
            enabled: i32::from(mode.uses_tls()),
        }
    }
}

/// Escopo só com espaços é o mesmo que nenhum.
fn blank_to_none(value: Option<String>) -> Option<String> {
    value.filter(|rules| !rules.trim().is_empty())
}

/// Replace `server.password` (the stored value) with the plaintext password.
///
/// - vault envelope → decrypt;
/// - empty column → legacy keychain install: read it once (last OS prompt),
///   re-encrypt into the vault and drop the keychain entry;
/// - plaintext column (pre-keychain install) → encrypt into the vault in place.
fn decrypt_password(conn: &Connection, server: &mut Server) {
    let Some(id) = server.id else { return };
    let stored = std::mem::take(&mut server.password);

    if vault::is_envelope(&stored) {
        if let Some(plain) = vault::decrypt(&stored) {
            server.password = plain;
        }
        return;
    }

    // Legacy value: keychain (empty column) or plaintext column.
    let plaintext = if stored.is_empty() {
        secrets::get_password(id)
    } else {
        Some(stored)
    };

    let Some(plain) = plaintext else { return };

    // Migrate into the vault so future reads never touch the keychain again.
    if let Ok(envelope) = vault::encrypt(&plain) {
        let _ = conn.execute(
            "UPDATE servers SET password = ?1 WHERE id = ?2",
            params![envelope, id],
        );
        secrets::delete_password(id);
    }

    server.password = plain;
}

pub(crate) fn parse_db_type(s: String) -> DatabaseType {
    match s.to_lowercase().as_str() {
        "mysql" => DatabaseType::Mysql,
        "sqlite" => DatabaseType::Sqlite,
        "mongodb" => DatabaseType::Mongodb,
        "redis" => DatabaseType::Redis,
        _ => DatabaseType::Postgres,
    }
}

pub(crate) fn db_type_to_string(db_type: &DatabaseType) -> &'static str {
    match db_type {
        DatabaseType::Postgres => "postgres",
        DatabaseType::Mysql => "mysql",
        DatabaseType::Sqlite => "sqlite",
        DatabaseType::Mongodb => "mongodb",
        DatabaseType::Redis => "redis",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::database::init_storage;

    fn sample_input() -> ServerInput {
        ServerInput {
            name: "vault-test".into(),
            db_type: DatabaseType::Postgres,
            host: "localhost".into(),
            port: 5432,
            username: "user".into(),
            password: Some("s3cret".into()),
            default_database: None,
            ssl_mode: None,
            ssl_root_cert: None,
            connection_uri: None,
            scope_databases: None,
            scope_schemas: None,
            group_id: None,
            assistant_sample_values: false,
            display_timezone: None,
        }
    }

    #[test]
    fn password_is_encrypted_at_rest() {
        vault::init_for_tests();
        let storage = Mutex::new(init_storage(":memory:").unwrap());

        let created = create(&storage, sample_input()).unwrap();
        let id = created.id.unwrap();

        // The returned value keeps the plaintext for immediate use.
        assert_eq!(created.password, "s3cret");

        // The SQLite column stores ciphertext, never the plaintext.
        let stored: String = storage
            .lock()
            .query_row("SELECT password FROM servers WHERE id = ?", [id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_ne!(stored, "s3cret", "password leaked to SQLite column");
        assert!(vault::is_envelope(&stored), "expected a vault envelope");

        // Round-trip: get_by_id decrypts back to the plaintext.
        assert_eq!(get_by_id(&storage, id).unwrap().password, "s3cret");

        // Metadata paths never expose the secret.
        assert_eq!(get_by_id_meta(&storage, id).unwrap().password, "");
        assert_eq!(get_all(&storage).unwrap()[0].password, "");
    }

    #[test]
    fn update_without_password_keeps_the_stored_one() {
        vault::init_for_tests();
        let storage = Mutex::new(init_storage(":memory:").unwrap());
        let id = create(&storage, sample_input()).unwrap().id.unwrap();

        // Só o nome: a senha salva fica, e o retorno não traz o texto cifrado
        let renamed = ServerInput { name: "renamed".into(), password: None, ..sample_input() };
        let updated = update(&storage, id, renamed).unwrap();
        assert_eq!(updated.name, "renamed");
        assert_eq!(updated.password, "");
        assert_eq!(get_by_id(&storage, id).unwrap().password, "s3cret");

        // Senha nova troca; vazia explícita remove
        let changed = ServerInput { password: Some("n3w".into()), ..sample_input() };
        update(&storage, id, changed).unwrap();
        assert_eq!(get_by_id(&storage, id).unwrap().password, "n3w");
        let removed = ServerInput { password: Some(String::new()), ..sample_input() };
        update(&storage, id, removed).unwrap();
        assert_eq!(get_by_id(&storage, id).unwrap().password, "");
    }

    #[test]
    fn session_timezone_is_stored_only_where_supported_and_valid() {
        vault::init_for_tests();
        let storage = Mutex::new(init_storage(":memory:").unwrap());
        let with_zone = |db_type, zone: &str| ServerInput {
            db_type,
            display_timezone: Some(zone.into()),
            ..sample_input()
        };

        let created = create(&storage, with_zone(DatabaseType::Postgres, " America/Sao_Paulo ")).unwrap();
        assert_eq!(created.display_timezone.as_deref(), Some("America/Sao_Paulo"));
        let id = created.id.unwrap();

        // Nome que não é de fuso (iria para as opções da conexão) não grava
        let bad = update(&storage, id, with_zone(DatabaseType::Postgres, "UTC -c x=y")).unwrap();
        assert_eq!(bad.display_timezone, None);
        // Banco sem fuso de sessão não grava
        let mongo = update(&storage, id, with_zone(DatabaseType::Mongodb, "UTC")).unwrap();
        assert_eq!(mongo.display_timezone, None);
    }

    #[test]
    fn sample_values_only_stay_on_where_the_database_sends_them() {
        vault::init_for_tests();
        let storage = Mutex::new(init_storage(":memory:").unwrap());
        let mongo = ServerInput {
            db_type: DatabaseType::Mongodb,
            port: 27017,
            assistant_sample_values: true,
            ..sample_input()
        };
        let id = create(&storage, mongo).unwrap().id.unwrap();
        assert!(get_by_id_meta(&storage, id).unwrap().assistant_sample_values);
        assert!(get_all(&storage).unwrap()[0].assistant_sample_values);

        // Desligar grava desligado; o Postgres não manda valores, então grava
        // desligado mesmo pedindo
        let off = update(&storage, id, ServerInput { db_type: DatabaseType::Mongodb, ..sample_input() }).unwrap();
        assert!(!off.assistant_sample_values);
        let postgres = ServerInput {
            assistant_sample_values: true,
            ..sample_input()
        };
        assert!(!update(&storage, id, postgres).unwrap().assistant_sample_values);
    }

    #[test]
    fn scope_round_trips_and_blank_means_none() {
        vault::init_for_tests();
        // A tabela nasce sem as colunas de escopo: quem as cria é a migração
        let storage = Mutex::new(init_storage(":memory:").unwrap());

        let created = create(
            &storage,
            ServerInput {
                scope_schemas: Some("tenant_*, !tenant_test*".into()),
                scope_databases: Some("   ".into()),
                ..sample_input()
            },
        )
        .unwrap();
        let id = created.id.unwrap();
        let meta = get_by_id_meta(&storage, id).unwrap();
        assert_eq!(meta.scope_schemas.as_deref(), Some("tenant_*, !tenant_test*"));
        assert_eq!(meta.scope_databases, None);

        let updated = update(
            &storage,
            id,
            ServerInput {
                scope_databases: Some("tenantdb_*".into()),
                ..sample_input()
            },
        )
        .unwrap();
        assert_eq!(updated.scope_databases.as_deref(), Some("tenantdb_*"));
        assert_eq!(updated.scope_schemas, None);
    }

    #[test]
    fn ssl_mode_is_adjusted_to_the_database_and_round_trips() {
        vault::init_for_tests();
        let storage = Mutex::new(init_storage(":memory:").unwrap());

        let pg = create(
            &storage,
            ServerInput {
                ssl_mode: Some(SslMode::VerifyCa),
                ssl_root_cert: Some("/certs/ca.pem".into()),
                ..sample_input()
            },
        )
        .unwrap();
        let meta = get_by_id_meta(&storage, pg.id.unwrap()).unwrap();
        assert_eq!(meta.ssl_mode, SslMode::VerifyCa);
        assert_eq!(meta.ssl_root_cert.as_deref(), Some("/certs/ca.pem"));

        // Mongo não checa só a CA: sobe para verify-full
        let mongo = create(
            &storage,
            ServerInput {
                db_type: DatabaseType::Mongodb,
                ssl_mode: Some(SslMode::VerifyCa),
                ..sample_input()
            },
        )
        .unwrap();
        assert_eq!(mongo.ssl_mode, SslMode::VerifyFull);

        // Sem verificar, a CA não é guardada; o ssl_enabled segue em par
        let updated = update(
            &storage,
            pg.id.unwrap(),
            ServerInput {
                ssl_mode: Some(SslMode::Require),
                ssl_root_cert: Some("/certs/ca.pem".into()),
                ..sample_input()
            },
        )
        .unwrap();
        assert_eq!(updated.ssl_mode, SslMode::Require);
        assert_eq!(updated.ssl_root_cert, None);
        let enabled: i32 = storage
            .lock()
            .query_row("SELECT ssl_enabled FROM servers WHERE id = ?", [pg.id.unwrap()], |r| r.get(0))
            .unwrap();
        assert_eq!(enabled, 1);
    }

    #[test]
    fn legacy_ssl_enabled_migrates_to_require() {
        vault::init_for_tests();
        let path = std::env::temp_dir().join(format!("octapus-ssl-migration-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            // Esquema de antes do ssl_mode
            let old = Connection::open(&path).unwrap();
            old.execute_batch(
                "CREATE TABLE servers (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
                    db_type TEXT NOT NULL DEFAULT 'postgres', host TEXT NOT NULL,
                    port INTEGER NOT NULL DEFAULT 5432, username TEXT NOT NULL,
                    password TEXT NOT NULL, default_database TEXT,
                    ssl_enabled INTEGER NOT NULL DEFAULT 0, connection_uri TEXT,
                    created_at INTEGER NOT NULL DEFAULT 0);
                 INSERT INTO servers (name, host, username, password, ssl_enabled)
                 VALUES ('com', 'h', 'u', '', 1), ('sem', 'h', 'u', '', 0);",
            )
            .unwrap();
        }

        let storage = Mutex::new(init_storage(&path).unwrap());
        let modes: Vec<SslMode> = get_all(&storage).unwrap().into_iter().map(|s| s.ssl_mode).collect();
        assert_eq!(modes, vec![SslMode::Require, SslMode::Disable]);
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }
}
