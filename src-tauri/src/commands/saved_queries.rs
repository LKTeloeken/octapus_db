use tauri::State;

use crate::error::Result;
use crate::models::{SavedQuery, SavedQueryInput};
use crate::state::AppState;
use crate::storage::repositories::saved_queries;

#[tauri::command]
pub fn list_saved_queries(state: State<'_, AppState>) -> Result<Vec<SavedQuery>> {
    saved_queries::get_all(&state.storage)
}

#[tauri::command]
pub fn create_saved_query(state: State<'_, AppState>, input: SavedQueryInput) -> Result<SavedQuery> {
    saved_queries::create(&state.storage, input)
}

#[tauri::command]
pub fn update_saved_query(
    state: State<'_, AppState>,
    id: i64,
    input: SavedQueryInput,
) -> Result<SavedQuery> {
    saved_queries::update(&state.storage, id, input)
}

#[tauri::command]
pub fn delete_saved_query(state: State<'_, AppState>, id: i64) -> Result<()> {
    saved_queries::delete(&state.storage, id)
}
