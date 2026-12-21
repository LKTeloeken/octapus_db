import { useEffect } from 'react';
import { setWebviewZoom } from '@/api/window';
import { useShortcuts } from '@/lib/keybindings/use-shortcuts';
import { useUiStore, ZOOM_STEP } from '@/stores/ui-store';

/**
 * Zoom da janela: aplica o valor guardado (ao abrir o app e a cada mudança)
 * e liga os atalhos de aumentar, diminuir e voltar a 100%.
 */
export const useZoom = () => {
  const zoom = useUiStore(state => state.zoom);
  const setZoom = useUiStore(state => state.setZoom);

  useEffect(() => {
    void setWebviewZoom(zoom);
  }, [zoom]);

  useShortcuts({
    'app.zoomIn': () => setZoom(useUiStore.getState().zoom + ZOOM_STEP),
    'app.zoomOut': () => setZoom(useUiStore.getState().zoom - ZOOM_STEP),
    'app.zoomReset': () => setZoom(1),
  });
};
