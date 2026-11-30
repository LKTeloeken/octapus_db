use std::collections::HashMap;

use crate::error::{Error, Result};

/// Safely quotes a PostgreSQL identifier (prevents SQL injection on names).
pub fn quote_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// Erro do servidor ao gravar pela grade (INSERT/UPDATE/DELETE): a mensagem
/// do Postgres com o `DETAIL` ("Key (id)=(1) already exists."), que é o que
/// diz qual linha esbarrou na restrição. O `Display` do tokio-postgres é só
/// "db error". Só para ação do próprio usuário: o caminho do assistente usa
/// `read_only::db_error`, sem o `DETAIL` (RN-10).
pub fn write_error(error: tokio_postgres::Error) -> Error {
    match error.as_db_error() {
        Some(db) => Error::Query(with_detail(db.message(), db.detail())),
        None => error.into(),
    }
}

fn with_detail(message: &str, detail: Option<&str>) -> String {
    match detail.map(str::trim).filter(|detail| !detail.is_empty()) {
        Some(detail) => format!("{message}\nDETAIL: {detail}"),
        None => message.to_string(),
    }
}

/// Metadata for a single table column, in physical (`attnum`) order.
pub struct ColumnMeta {
    pub name: String,
    /// Internal Postgres type name (e.g. `int4`, `jsonb`, `timestamptz`) — this
    /// is what the frontend uses to pick the right cell editor.
    pub type_name: String,
    /// `format_type()` output (e.g. `integer`, `jsonb`, `timestamp with time
    /// zone`) — used to build `$N::text::<type>` casts on edits.
    pub format_type: String,
    pub type_oid: u32,
}

/// Fetches the ordered column metadata for a given table.
pub async fn get_columns_ordered(
    client: &deadpool_postgres::Object,
    schema: &str,
    table: &str,
) -> Result<Vec<ColumnMeta>> {
    let rows = client
        .query(
            "SELECT a.attname::text, t.typname::text, \
                    format_type(a.atttypid, a.atttypmod), a.atttypid \
             FROM pg_attribute a \
             JOIN pg_class c ON c.oid = a.attrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_type t ON t.oid = a.atttypid \
             WHERE n.nspname = $1 \
               AND c.relname = $2 \
               AND a.attnum > 0 \
               AND NOT a.attisdropped \
             ORDER BY a.attnum",
            &[&schema, &table],
        )
        .await
        .map_err(write_error)?;

    let columns: Vec<ColumnMeta> = rows
        .iter()
        .map(|r| ColumnMeta {
            name: r.get(0),
            type_name: r.get(1),
            format_type: r.get(2),
            type_oid: r.get(3),
        })
        .collect();

    if columns.is_empty() {
        return Err(Error::InvalidQuery(format!(
            "Table {schema}.{table} not found or has no columns"
        )));
    }

    Ok(columns)
}

/// Fetches a mapping of `column_name -> format_type` for a given table
/// (used for type validation and `::text::<type>` casts).
pub async fn get_column_types(
    client: &deadpool_postgres::Object,
    schema: &str,
    table: &str,
) -> Result<HashMap<String, String>> {
    Ok(get_columns_ordered(client, schema, table)
        .await?
        .into_iter()
        .map(|c| (c.name, c.format_type))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_error_message_carries_the_detail() {
        assert_eq!(
            with_detail(
                "duplicate key value violates unique constraint \"users_pkey\"",
                Some("Key (id)=(1) already exists."),
            ),
            "duplicate key value violates unique constraint \"users_pkey\"\nDETAIL: Key (id)=(1) already exists.",
        );
    }

    #[test]
    fn write_error_message_without_detail_is_just_the_message() {
        assert_eq!(with_detail("permission denied for table users", None), "permission denied for table users");
        assert_eq!(with_detail("permission denied for table users", Some("  ")), "permission denied for table users");
    }
}
