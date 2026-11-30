mod assistant;
mod backup;
mod browse;
mod catalog;
mod export;
mod import;
mod logs;
mod servers;
mod connections;
mod queries;
mod saved_queries;
mod session;
mod settings;
mod structure;
// O updater só existe em desktop (ver lib.rs)
#[cfg(desktop)]
mod updater;

pub use assistant::*;
pub use backup::*;
pub use browse::*;
pub use catalog::*;
pub use export::*;
pub use import::*;
pub use logs::*;
pub use servers::*;
pub use connections::*;
pub use queries::*;
pub use saved_queries::*;
pub use session::*;
pub use settings::*;
pub use structure::*;
#[cfg(desktop)]
pub use updater::*;

use std::sync::Arc;
use std::time::Duration;

use tauri::State;

use crate::adapters::DatabaseAdapter;
use crate::error::Result;
use crate::state::AppState;
use crate::storage::repositories::servers as server_store;

/// Um adapter parado há mais que isto leva um ping antes de ser usado.
const PING_AFTER_IDLE: Duration = Duration::from_secs(30);

/// Resolve the adapter for a connection, reusing the already-open pool when it
/// exists. The server password is decrypted from the vault *only* on a real
/// cache miss (when the pool has to be created), so the steady-state command
/// path — browsing, listing structure, running queries against an open
/// connection — never touches it.
///
/// Um adapter em cache pode estar com a conexão morta (idle timeout do servidor,
/// rede que caiu enquanto o app ficou aberto). Se ele ficou parado mais de
/// [`PING_AFTER_IDLE`], fazemos um ping antes de devolvê-lo; se falhar,
/// descartamos o cache e reconectamos — só nesse caminho de reconexão real a
/// senha é decifrada. No Postgres o pool ainda testa, por conexão, as que
/// ficaram ociosas (`pool.rs`).
pub async fn connect_adapter(
    state: &State<'_, AppState>,
    server_id: i64,
    database: &str,
) -> Result<Arc<dyn DatabaseAdapter>> {
    if let Some(adapter) = state
        .connections
        .get_live(server_id, database, PING_AFTER_IDLE)
        .await
    {
        return Ok(adapter);
    }

    let server = server_store::get_by_id(&state.storage, server_id)?;
    state
        .connections
        .get_or_connect(&server, database)
        .await
}
