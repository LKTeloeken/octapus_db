import { useZoom } from './use-zoom';

/** Monta o zoom da janela uma vez, na raiz do app */
export const ZoomHost = () => {
  useZoom();
  return null;
};
