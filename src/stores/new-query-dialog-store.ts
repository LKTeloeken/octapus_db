import { create } from 'zustand';

/**
 * Diálogo "Nova consulta": escolher servidor e database quando não há aba
 * aberta de onde herdar (Cmd/Ctrl+T e o "+" da barra de abas).
 */
interface NewQueryDialogState {
  open: boolean;
  setOpen: (open: boolean) => void;
}

export const useNewQueryDialogStore = create<NewQueryDialogState>(set => ({
  open: false,
  setOpen: open => set({ open }),
}));
