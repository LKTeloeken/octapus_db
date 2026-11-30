import { useState } from 'react';
import toast from 'react-hot-toast';
import { errorMessage } from '@/lib/error-message';
import { useCreateSavedQuery } from '@/queries/use-saved-queries';
import { useServers } from '@/queries/use-servers';
import { useSavedQueriesDialogStore } from '@/stores/saved-queries-dialog-store';
import { useTabsStore } from '@/stores/tabs-store';

/** Dá nome à consulta da aba e a salva; a aba passa a ser essa consulta */
export function useSaveQueryDialog(tabId: string) {
  const close = useSavedQueriesDialogStore(state => state.close);
  const setQuerySaved = useTabsStore(state => state.setQuerySaved);
  const { data: servers } = useServers();
  const create = useCreateSavedQuery();
  const [name, setName] = useState('');

  const submit = async () => {
    const tab = useTabsStore.getState().tabs.get(tabId);
    if (!tab || tab.kind !== 'query' || !name.trim()) return;
    const dbType = servers?.find(server => server.id === tab.serverId)?.dbType;
    if (!dbType) return;

    try {
      const saved = await create.mutateAsync({
        name,
        query: tab.content,
        dbType,
        serverId: tab.serverId,
        database: tab.database,
      });
      setQuerySaved(tab.id, saved.id, saved.name);
      toast.success(`Consulta "${saved.name}" salva`);
      close();
    } catch (error) {
      toast.error(errorMessage(error));
    }
  };

  return {
    name,
    setName,
    canSave: name.trim() !== '' && !create.isPending,
    isSaving: create.isPending,
    submit,
    close,
  };
}
