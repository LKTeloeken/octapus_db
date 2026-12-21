import { useCallback, useMemo, useState } from 'react';
import { errorMessage } from '@/lib/error-message';
import { useDatabases } from '@/queries/use-databases';
import { useServers } from '@/queries/use-servers';
import { useNewQueryDialogStore } from '@/stores/new-query-dialog-store';
import { useTabsStore } from '@/stores/tabs-store';

/**
 * Servidor e database da nova aba de query. O servidor começa no primeiro da
 * lista; o database, no padrão do servidor (ou no primeiro que ele listar).
 * A lista de databases só é pedida com o diálogo aberto — ela conecta.
 */
export function useNewQueryDialog() {
  const open = useNewQueryDialogStore(state => state.open);
  const setOpen = useNewQueryDialogStore(state => state.setOpen);
  const openQueryTab = useTabsStore(state => state.openQueryTab);

  const { data: servers = [] } = useServers();
  const [pickedServerId, setPickedServerId] = useState<number | null>(null);
  // Escolha do database por servidor: trocar de servidor volta ao padrão dele
  const [pickedDatabase, setPickedDatabase] = useState<{
    serverId: number;
    database: string;
  } | null>(null);

  const server = useMemo(
    () => servers.find(item => item.id === pickedServerId) ?? servers[0],
    [servers, pickedServerId],
  );

  const {
    data: databases = [],
    isLoading,
    error,
  } = useDatabases(server?.id, { enabled: open && !!server });

  const database = useMemo(() => {
    if (!server) return '';
    if (pickedDatabase?.serverId === server.id) return pickedDatabase.database;
    const names = databases.map(item => item.name);
    if (server.defaultDatabase && names.includes(server.defaultDatabase))
      return server.defaultDatabase;
    // Sem a lista (carregando ou falhou), o padrão do servidor ainda serve
    return names[0] ?? server.defaultDatabase ?? '';
  }, [server, pickedDatabase, databases]);

  const close = useCallback(() => setOpen(false), [setOpen]);

  const submit = useCallback(() => {
    if (!server || !database) return;
    openQueryTab({ serverId: server.id, database });
    setOpen(false);
  }, [server, database, openQueryTab, setOpen]);

  return {
    open,
    servers,
    serverId: server?.id ?? null,
    setServerId: setPickedServerId,
    databases,
    database,
    setDatabase: (name: string) =>
      server && setPickedDatabase({ serverId: server.id, database: name }),
    isLoadingDatabases: isLoading,
    databasesError: error ? errorMessage(error) : null,
    canSubmit: !!server && !!database,
    submit,
    close,
  };
}
