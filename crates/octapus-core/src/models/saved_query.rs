use serde::{Deserialize, Serialize};

use super::DatabaseType;

/// Consulta salva pelo usuário para reusar (`saved_queries` no SQLite local).
/// Vale para qualquer servidor do mesmo tipo de banco; o servidor e o
/// database de onde ela veio ficam só como sugestão de onde abrir.
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedQuery {
    pub id: i64,
    pub name: String,
    /// O texto do editor, como foi salvo
    pub query: String,
    /// Dialeto: SQL do Postgres/SQLite, shell do Mongo, comandos do Redis
    pub db_type: DatabaseType,
    /// Servidor de origem; `None` se ele foi excluído depois
    pub server_id: Option<i64>,
    pub database: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// O que o front manda ao criar ou regravar uma consulta salva.
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedQueryInput {
    pub name: String,
    pub query: String,
    pub db_type: DatabaseType,
    #[cfg_attr(test, ts(optional = nullable))]
    pub server_id: Option<i64>,
    #[cfg_attr(test, ts(optional = nullable))]
    pub database: Option<String>,
}
