use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};

use crate::adapters::{create_adapter, DatabaseAdapter, PoolStats};
use crate::error::{Error, Result};
use crate::models::{ConnectionId, Server};

/// Um adapter aberto e quando foi usado pela última vez.
struct Cached {
    adapter: Arc<dyn DatabaseAdapter>,
    last_used: Mutex<Instant>,
}

impl Cached {
    fn new(adapter: Arc<dyn DatabaseAdapter>) -> Arc<Self> {
        Arc::new(Self {
            adapter,
            last_used: Mutex::new(Instant::now()),
        })
    }

    /// Marca o uso e devolve há quanto tempo estava parado.
    fn touch(&self) -> Duration {
        let mut last_used = self.last_used.lock();
        let idle = last_used.elapsed();
        *last_used = Instant::now();
        idle
    }
}

pub struct ConnectionService {
    adapters: RwLock<HashMap<ConnectionId, Arc<Cached>>>,
}

impl ConnectionService {
    pub fn new() -> Self {
        Self {
            adapters: RwLock::new(HashMap::new()),
        }
    }

    /// Return an already-open adapter, or `None` if the connection isn't
    /// established yet, together with how long it sat unused (callers decide
    /// whether a liveness ping is worth it). Never creates a pool, so it never
    /// needs the password.
    pub fn get_cached(
        &self,
        server_id: i64,
        database: &str,
    ) -> Option<(Arc<dyn DatabaseAdapter>, Duration)> {
        let conn_id = ConnectionId::new(server_id, database);
        let adapters = self.adapters.read();
        let cached = adapters.get(&conn_id)?;
        let idle = cached.touch();
        Some((Arc::clone(&cached.adapter), idle))
    }

    /// O adapter em cache, se está vivo: usado há pouco volta direto; parado
    /// há mais que `ping_after` leva um ping antes — e sai do cache se falhar
    /// (quem chama reconecta). O ping incondicional custava três idas e voltas
    /// em todo comando (perf/catalog/BASELINE.md, H6).
    pub async fn get_live(
        &self,
        server_id: i64,
        database: &str,
        ping_after: Duration,
    ) -> Option<Arc<dyn DatabaseAdapter>> {
        let (adapter, idle) = self.get_cached(server_id, database)?;
        if idle < ping_after {
            return Some(adapter);
        }
        if let Err(error) = adapter.test_connection().await {
            log::info!(
                "server {server_id} db {database}: conexão parada há {}s não respondeu ao ping ({error}); reconectando",
                idle.as_secs()
            );
            self.disconnect(server_id, database);
            return None;
        }
        Some(adapter)
    }

    /// Get or create an adapter for the given connection
    pub async fn get_or_connect(
        &self,
        server: &Server,
        database: &str,
    ) -> Result<Arc<dyn DatabaseAdapter>> {
        let server_id = server.id.ok_or(Error::InvalidState("Server has no ID".into()))?;
        let conn_id = ConnectionId::new(server_id, database);

        // Fast path: adapter exists (lock is not held across the await below)
        {
            let adapters = self.adapters.read();
            if let Some(cached) = adapters.get(&conn_id) {
                cached.touch();
                return Ok(Arc::clone(&cached.adapter));
            }
        }

        // Slow path: create adapter. Concurrent creations may race; the
        // first inserted adapter wins and duplicates are dropped.
        let started = std::time::Instant::now();
        let adapter = match create_adapter(server, database).await {
            Ok(adapter) => adapter,
            Err(error) => {
                log::warn!(
                    "server {server_id} db {database} ({:?}): falha ao conectar: {error}",
                    server.db_type
                );
                return Err(error);
            }
        };
        log::info!(
            "server {server_id} db {database} ({:?}): conectado em {} ms",
            server.db_type,
            started.elapsed().as_millis()
        );

        let mut adapters = self.adapters.write();
        Ok(Arc::clone(
            &adapters.entry(conn_id).or_insert_with(|| Cached::new(adapter)).adapter,
        ))
    }

    /// Fecha os adapters sem uso há mais que `max_idle` (o pool fecha as
    /// conexões quando o último comando em andamento solta o adapter).
    ///
    /// Um adapter com comando em andamento não está ocioso, por mais que o
    /// comando demore: fora do cache, o `cancel_query` não o acharia. O tempo
    /// parado dele recomeça a contar daqui.
    pub fn evict_idle(&self, max_idle: Duration) -> usize {
        let mut adapters = self.adapters.write();
        let before = adapters.len();
        adapters.retain(|_, cached| {
            // Uma referência é a do cache; as outras são de quem está usando
            if Arc::strong_count(&cached.adapter) > 1 {
                cached.touch();
                return true;
            }
            cached.last_used.lock().elapsed() <= max_idle
        });
        before - adapters.len()
    }

    /// Disconnect from a specific database
    pub fn disconnect(&self, server_id: i64, database: &str) {
        let conn_id = ConnectionId::new(server_id, database);
        let mut adapters = self.adapters.write();
        adapters.remove(&conn_id);
    }

    /// Disconnect all databases for a server
    pub fn disconnect_server(&self, server_id: i64) {
        let mut adapters = self.adapters.write();
        adapters.retain(|k, _| k.server_id != server_id);
    }

    /// Get pool stats for a connection
    pub fn pool_stats(&self, server_id: i64, database: &str) -> Option<PoolStats> {
        let conn_id = ConnectionId::new(server_id, database);
        let adapters = self.adapters.read();
        adapters.get(&conn_id).and_then(|cached| cached.adapter.pool_stats())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DatabaseType, QueryOptions, SslMode};

    fn memory_server() -> Server {
        Server {
            id: Some(1),
            name: "memória".into(),
            db_type: DatabaseType::Sqlite,
            host: String::new(),
            port: 0,
            username: String::new(),
            password: String::new(),
            default_database: None,
            ssl_mode: SslMode::Disable,
            ssl_root_cert: None,
            connection_uri: Some(":memory:".into()),
            scope_databases: None,
            scope_schemas: None,
            group_id: None,
            assistant_sample_values: false,
            display_timezone: None,
            created_at: 0,
        }
    }

    /// Uma consulta mais longa que o tempo ocioso segura o adapter no cache:
    /// sem ele o `cancel_query` não acha a conexão e não cancela nada.
    #[tokio::test]
    async fn an_adapter_running_a_query_is_not_evicted_and_can_be_cancelled() {
        let service = ConnectionService::new();
        let adapter = service.get_or_connect(&memory_server(), "main").await.unwrap();
        // Sem contar como uso: só para encerrar a consulta se o teste falhar
        let weak = Arc::downgrade(&adapter);
        let run = tokio::spawn(async move {
            let endless = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) \
                           SELECT count(*) FROM n";
            let options = QueryOptions { query_id: Some("longa".into()), ..Default::default() };
            adapter.execute_query(endless, options).await
        });
        tokio::time::sleep(Duration::from_millis(200)).await;

        // Parada há mais que o limite, pelas contas do cache
        let evicted = service.evict_idle(Duration::from_millis(50));
        let cached = service.get_cached(1, "main");
        if let Some(adapter) = weak.upgrade() {
            adapter.cancel_query("longa").await.unwrap();
        }
        assert_eq!(evicted, 0, "o adapter em uso saiu do cache");
        assert!(cached.is_some(), "o cancel_query não acharia a conexão");
        let result = tokio::time::timeout(Duration::from_secs(10), run)
            .await
            .expect("a consulta não foi cancelada")
            .unwrap();
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");

        // Solto e parado, sai como antes
        drop(cached);
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(service.evict_idle(Duration::from_millis(50)), 1);
        assert!(service.get_cached(1, "main").is_none());
    }
}
