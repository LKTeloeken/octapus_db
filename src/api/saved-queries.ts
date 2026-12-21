import { call } from './client';
import { RustCommand } from './commands';
import type { SavedQuery, SavedQueryInput } from './types/saved-query.types';

/** As consultas salvas, as mexidas por último primeiro */
export function listSavedQueries(): Promise<SavedQuery[]> {
  return call<SavedQuery[]>(RustCommand.ListSavedQueries);
}

export function createSavedQuery(input: SavedQueryInput): Promise<SavedQuery> {
  return call<SavedQuery>(RustCommand.CreateSavedQuery, { input });
}

export function updateSavedQuery(
  id: number,
  input: SavedQueryInput,
): Promise<SavedQuery> {
  return call<SavedQuery>(RustCommand.UpdateSavedQuery, { id, input });
}

export function deleteSavedQuery(id: number): Promise<void> {
  return call<void>(RustCommand.DeleteSavedQuery, { id });
}
