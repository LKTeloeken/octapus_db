import { create } from 'zustand';

/**
 * Qual diálogo das consultas salvas está aberto: o de dar nome (para a aba
 * `tabId`) ou o seletor. Num store porque abrem pelo atalho global e pelos
 * botões da toolbar do editor.
 */
export type SavedQueriesDialog =
  | { kind: 'save'; tabId: string }
  | { kind: 'open' }
  | null;

interface SavedQueriesDialogState {
  dialog: SavedQueriesDialog;
  open: (dialog: Exclude<SavedQueriesDialog, null>) => void;
  close: () => void;
}

export const useSavedQueriesDialogStore = create<SavedQueriesDialogState>(
  set => ({
    dialog: null,
    open: dialog => set({ dialog }),
    close: () => set({ dialog: null }),
  }),
);
