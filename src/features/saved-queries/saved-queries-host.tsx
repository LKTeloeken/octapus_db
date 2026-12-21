import { useShortcuts } from '@/lib/keybindings/use-shortcuts';
import { useSavedQueriesDialogStore } from '@/stores/saved-queries-dialog-store';
import { SaveQueryDialog } from './save-query-dialog';
import { SavedQueriesDialog } from './saved-queries-dialog';
import { useSaveQuery } from './use-save-query';

/**
 * Consultas salvas na raiz do app: os atalhos de salvar e de abrir o seletor
 * e o diálogo da vez. Os diálogos só montam abertos, então o estado deles
 * (nome digitado, busca) nasce limpo a cada vez.
 */
export const SavedQueriesHost = () => {
  const dialog = useSavedQueriesDialogStore(state => state.dialog);
  const open = useSavedQueriesDialogStore(state => state.open);
  const saveQuery = useSaveQuery();

  useShortcuts({
    'queries.save': saveQuery,
    'queries.open': () => open({ kind: 'open' }),
  });

  if (dialog?.kind === 'save') return <SaveQueryDialog tabId={dialog.tabId} />;
  if (dialog?.kind === 'open') return <SavedQueriesDialog />;
  return null;
};
