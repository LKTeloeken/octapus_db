import { useCallback } from 'react';
import toast from 'react-hot-toast';
import { errorMessage } from '@/lib/error-message';
import {
  useSavedQueries,
  useUpdateSavedQuery,
} from '@/queries/use-saved-queries';
import { useServers } from '@/queries/use-servers';
import { useSavedQueriesDialogStore } from '@/stores/saved-queries-dialog-store';
import { useTabsStore } from '@/stores/tabs-store';

/**
 * "Salvar consulta" da aba de query ativa. Aba já ligada a uma consulta
 * salva: regrava direto, sem perguntar. Senão, abre o diálogo do nome.
 */
export const useSaveQuery = () => {
  const { data: servers } = useServers();
  const { data: savedQueries } = useSavedQueries();
  const update = useUpdateSavedQuery();
  const openDialog = useSavedQueriesDialogStore(state => state.open);

  return useCallback(() => {
    const { tabs, activeTabId } = useTabsStore.getState();
    const tab = activeTabId ? tabs.get(activeTabId) : undefined;
    if (!tab || tab.kind !== 'query') {
      toast('Abra uma aba de consulta para salvar.');
      return;
    }
    if (!tab.content.trim()) {
      toast('O editor está vazio: não há consulta para salvar.');
      return;
    }

    const linked = savedQueries?.find(item => item.id === tab.savedQueryId);
    if (!linked) {
      openDialog({ kind: 'save', tabId: tab.id });
      return;
    }

    const dbType =
      servers?.find(server => server.id === tab.serverId)?.dbType ??
      linked.dbType;
    update.mutate(
      {
        id: linked.id,
        input: {
          name: linked.name,
          query: tab.content,
          dbType,
          serverId: tab.serverId,
          database: tab.database,
        },
      },
      {
        onSuccess: saved => toast.success(`Consulta "${saved.name}" salva`),
        onError: error => toast.error(errorMessage(error)),
      },
    );
  }, [servers, savedQueries, update, openDialog]);
};
