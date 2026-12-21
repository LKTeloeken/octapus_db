mod commands;
mod logging;
mod window_chrome;

// O núcleo (`crates/octapus-core`) nos mesmos caminhos de antes: os comandos
// seguem dizendo `crate::models`, `crate::error`…
#[allow(unused_imports)]
use octapus_core::{adapters, assistant, catalog, error, models, services, state, storage};

use std::sync::Arc;
use std::time::Duration;

use models::{BACKUP_EVENT, CATALOG_EVENT};
use state::AppState;
use tauri::{Builder, Emitter, Manager, WindowEvent};

const MAINTENANCE_EVERY: Duration = Duration::from_secs(60);
/// Pools sem uso há mais que isto fecham (navegar por dezenas de databases de
/// tenant não pode acumular conexões no servidor do cliente)
const ADAPTER_IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = Builder::default()
        // Primeiro plugin: o resto da partida já loga
        .plugin(logging::plugin())
        .setup(|app| {
            logging::install_panic_hook();
            log::info!(
                "Octapus {} iniciando ({} {})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            );

            let app_data_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to get app data directory");

            let state = AppState::open(&app_data_dir).expect("Failed to initialize storage");
            let events = app.handle().clone();
            state.catalog.init(
                app_data_dir.join("catalog"),
                Arc::new(move |event| {
                    let _ = events.emit(CATALOG_EVENT, event);
                }),
            );
            let events = app.handle().clone();
            state.backups.init(Arc::new(move |event| {
                let _ = events.emit(BACKUP_EVENT, event);
            }));
            app.manage(state);

            // Manutenção: catálogos vencidos saem do disco na partida; a cada
            // minuto, conexões ociosas fecham e o teto de memória é respeitado.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<AppState>();
                match state.catalog.purge_expired() {
                    Ok(0) => {}
                    Ok(purged) => log::info!("catálogo: {purged} arquivo(s) vencido(s) apagado(s)"),
                    Err(error) => log::warn!("catálogo: falha ao apagar os vencidos: {error}"),
                }
                let mut tick = tokio::time::interval(MAINTENANCE_EVERY);
                tick.tick().await;
                loop {
                    tick.tick().await;
                    state.catalog.maintenance().await;
                    let evicted = state.connections.evict_idle(ADAPTER_IDLE_TIMEOUT);
                    if evicted > 0 {
                        log::debug!("{evicted} conexão(ões) ociosa(s) fechada(s)");
                    }
                }
            });

            if let Some(window) = app.get_webview_window("main") {
                window_chrome::hide_traffic_lights(&window.as_ref().window());
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Resized(_) = event {
                window_chrome::hide_traffic_lights(window);
            }
        })
        .invoke_handler(tauri::generate_handler![
            // Servers
            commands::create_server,
            commands::get_all_servers,
            commands::get_server,
            commands::update_server,
            commands::delete_server,
            commands::set_server_group,
            // Grupos de servidores
            commands::get_all_server_groups,
            commands::create_server_group,
            commands::rename_server_group,
            commands::delete_server_group,
            // Consultas salvas
            commands::list_saved_queries,
            commands::create_saved_query,
            commands::update_saved_query,
            commands::delete_saved_query,
            // Importar conexões de outros apps
            commands::import_detect_sources,
            commands::import_preview,
            commands::import_commit,
            commands::import_discard,
            // Connections
            commands::connect,
            commands::disconnect,
            commands::test_connection,
            commands::test_server_input,
            commands::get_pool_stats,
            // Queries
            commands::execute_query,
            commands::execute_statement,
            commands::apply_row_edits,
            commands::insert_rows,
            commands::delete_rows,
            commands::save_row_changes,
            commands::execute_transaction,
            commands::cancel_query,
            // Browse (server-side pagination/sort/filter)
            commands::fetch_table_data,
            commands::get_capabilities,
            commands::get_db_capabilities,
            // Exportação de resultados
            commands::write_export_file,
            // Structure (lazy loading)
            commands::list_databases,
            commands::list_schemas,
            commands::list_tables,
            commands::list_columns,
            commands::list_indexes,
            commands::list_schemas_with_tables,
            commands::preview_structure_change,
            commands::apply_structure_change,
            // Catálogo de metadados (árvore, busca, autocomplete em escala)
            commands::catalog_open,
            commands::catalog_status,
            commands::catalog_children,
            commands::catalog_search,
            commands::catalog_resolve,
            commands::catalog_complete,
            commands::catalog_drift,
            commands::catalog_compare_schemas,
            commands::catalog_refresh,
            commands::catalog_cancel,
            commands::catalog_relation_size,
            commands::catalog_objects,
            commands::catalog_folders,
            commands::catalog_object_definition,
            commands::catalog_shapes,
            commands::catalog_diagnostics,
            // Sessão do workspace (abas abertas)
            commands::load_session,
            commands::save_session,
            // Preferências do app
            commands::get_settings,
            commands::update_settings,
            // Diagnóstico: a pasta do log do app
            commands::open_log_dir,
            commands::report_webview_state,
            // O `octapus` de terminal (instalar a partir do app)
            commands::cli_status,
            commands::cli_install,
            // Backup e restauração (ferramentas nativas do Postgres)
            commands::pg_tools_detect,
            commands::pg_tools_status,
            commands::backup_preview,
            commands::backup_start,
            commands::backup_cancel,
            commands::restore_inspect,
            commands::restore_preview,
            commands::restore_start,
            // Assistente de consulta (cliente da API do assistente)
            commands::assistant_status,
            commands::assistant_redeem,
            commands::assistant_logout,
            commands::assistant_me,
            commands::assistant_consent_current,
            commands::assistant_consent_accept,
            commands::assistant_models,
            commands::assistant_conversations,
            commands::assistant_conversation,
            commands::assistant_conversation_create,
            commands::assistant_turn_ask,
            commands::assistant_turn_cancel,
            commands::assistant_turn_reply,
            commands::assistant_execute,
            commands::assistant_feedback_set,
            commands::assistant_feedback_clear,
            // Auto-update pelo canal beta (o estável usa o `check` do plugin)
            #[cfg(desktop)]
            commands::check_beta_update,
        ])
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_process::init());

    // O updater só existe em desktop — em mobile a dependência nem é compilada.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());

    builder
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
#[cfg(test)]
mod tests {
    /// O terminal acha a pasta de dados pelo identificador do app, sem o
    /// Tauri (`octapus_core::paths`): os dois têm que dizer o mesmo.
    #[test]
    fn core_data_dir_uses_the_app_identifier() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], octapus_core::paths::APP_IDENTIFIER);
    }
}
