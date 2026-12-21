import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import toast from 'react-hot-toast';
import { hasErrorCode } from '@/api/client';
import type { QueryColumnInfo, QueryMessage } from '@/api/types/query.types';
import type { SaveRowChanges } from '@/components/results-table/results-table.types';
import { usePendingChangesGuard } from '@/components/results-table/use-pending-changes-guard';
import { errorMessage } from '@/lib/error-message';
import { persistRowChanges } from '@/lib/persist-row-changes';
import {
  useApplyRowEdits,
  useDeleteRows,
  useInsertRows,
  useSaveRowChanges,
} from '@/queries/use-apply-row-edits';
import { useCapabilities } from '@/queries/use-capabilities';
import { useCancelQuery, useExecuteQuery } from '@/queries/use-execute-query';
import { useServers } from '@/queries/use-servers';
import {
  useQueryResultsStore,
  type BottomTab,
  type QueryLogEntry,
} from '@/stores/query-results-store';
import { useActivityStore } from '@/stores/activity-store';
import { useTabsStore, type QueryTab } from '@/stores/tabs-store';
import { useSqlCompletion } from './use-sql-completion';

const PLACEHOLDERS: Record<string, string> = {
  postgres: 'SELECT * FROM ...',
  mongodb: 'db.collection.find({ ... })',
  redis: 'GET user:1 · HGETALL session:abc · SCAN 0 MATCH user:*',
  sqlite: 'SELECT * FROM ...',
};

/** Identidade estável para abas sem log, evitando re-render por referência nova */
const EMPTY_LOG: QueryLogEntry[] = [];
const NO_COLUMNS: QueryColumnInfo[] = [];

export const useQueryRunner = (tab: QueryTab) => {
  const setQueryContent = useTabsStore(state => state.setQueryContent);
  const run = useQueryResultsStore(state => state.runs.get(tab.id) ?? null);
  const setRun = useQueryResultsStore(state => state.setRun);
  const appendRows = useQueryResultsStore(state => state.appendRows);

  const log = useQueryResultsStore(state => state.logs.get(tab.id));
  const seenCount = useQueryResultsStore(
    state => state.seenCounts.get(tab.id) ?? 0,
  );
  const bottomTab = useQueryResultsStore(
    state => state.bottomTabs.get(tab.id) ?? 'results',
  );
  const startLogEntry = useQueryResultsStore(state => state.startLogEntry);
  const appendMessages = useQueryResultsStore(state => state.appendMessages);
  const finishLogEntry = useQueryResultsStore(state => state.finishLogEntry);
  const clearLogInStore = useQueryResultsStore(state => state.clearLog);
  const setBottomTabInStore = useQueryResultsStore(state => state.setBottomTab);

  const executeQuery = useExecuteQuery();
  const applyEditsMutation = useApplyRowEdits();
  const insertRowsMutation = useInsertRows();
  const deleteRowsMutation = useDeleteRows();
  const saveRowChangesMutation = useSaveRowChanges();
  const cancelQueryMutation = useCancelQuery();
  const [isLoadingMore, setIsLoadingMore] = useState(false);

  // Sinal de vida da aba (ponto na aba, chip da barra de status, polvo)
  const setTabRunning = useActivityStore(state => state.setRunning);
  const running = executeQuery.isPending && !isLoadingMore;
  useEffect(() => {
    setTabRunning(tab.id, running);
    return () => setTabRunning(tab.id, false);
  }, [tab.id, running, setTabRunning]);
  // Id da execução em andamento: é ele que o `cancel_query` mira
  const runningQueryId = useRef<string | null>(null);

  const { data: servers } = useServers();
  const { data: capabilities } = useCapabilities(tab.serverId);
  const supportsSql = capabilities?.supportsSql ?? true;
  // Sem saber ainda (capabilities carregando), grava em etapas separadas
  const supportsAtomicSave = capabilities?.supportsAtomicSave === true;
  const supportsCancel = capabilities?.supportsQueryCancel === true;

  const sqlCompletion = useSqlCompletion({
    serverId: tab.serverId,
    database: tab.database,
    defaultSchema: tab.schema,
    enabled: supportsSql,
  });

  const server = servers?.find(s => s.id === tab.serverId);
  const dbType = server?.dbType ?? 'postgres';

  const executeRun = useCallback(
    async (query: string) => {
      if (!query.trim()) return;

      const entryId = startLogEntry(tab.id, query);

      // Um RAISE dentro de um loop dispara centenas de mensagens. Sem esse
      // buffer seria um set() do Zustand — e um re-render — por mensagem.
      let pending: QueryMessage[] = [];
      let frame: number | null = null;
      let sawDbError = false;
      let outcome: 'done' | 'error' | 'cancelled' = 'done';

      const flush = () => {
        frame = null;
        if (pending.length === 0) return;

        const batch = pending;
        pending = [];
        appendMessages(tab.id, entryId, batch);
      };

      const onMessage = (message: QueryMessage) => {
        if (message.kind === 'error') sawDbError = true;
        pending.push(message);
        frame ??= requestAnimationFrame(flush);
      };

      const queryId = crypto.randomUUID();
      runningQueryId.current = queryId;

      try {
        const result = await executeQuery.mutateAsync({
          serverId: tab.serverId,
          database: tab.database,
          query,
          options: { schema: tab.schema, queryId },
          onMessage,
        });
        setRun(tab.id, { query, result });
      } catch (error) {
        // Cancelada a pedido: fica o registro no log, sem cara de falha, e o
        // grid segue com o resultado anterior
        if (hasErrorCode(error, 'CANCELLED')) {
          outcome = 'cancelled';
          pending.push({
            kind: 'status',
            severity: 'STATUS',
            message: 'Consulta cancelada.',
            detail: null,
            hint: null,
            context: null,
            sqlState: null,
            position: null,
            timestampMs: Date.now(),
          });
          toast('Consulta cancelada.');
          return;
        }

        outcome = 'error';
        const message = errorMessage(error);
        toast.error(message);

        // Falha fora do banco (conexão, adapter) não passa pelo canal, então
        // não teria registro nenhum no log.
        if (!sawDbError) {
          pending.push({
            kind: 'error',
            severity: 'ERROR',
            message,
            detail: null,
            hint: null,
            context: null,
            sqlState: null,
            position: null,
            timestampMs: Date.now(),
          });
        }

        // O grid segue mostrando o resultado antigo depois de uma falha; a
        // informação útil está no log.
        setBottomTabInStore(tab.id, 'messages');
      } finally {
        if (runningQueryId.current === queryId) runningQueryId.current = null;
        if (frame !== null) cancelAnimationFrame(frame);
        flush();
        finishLogEntry(tab.id, entryId, outcome);
      }
    },
    [
      tab.id,
      tab.serverId,
      tab.database,
      tab.schema,
      executeQuery,
      setRun,
      startLogEntry,
      appendMessages,
      finishLogEntry,
      setBottomTabInStore,
    ],
  );

  const { mutate: requestCancel } = cancelQueryMutation;
  const cancelRun = useCallback(() => {
    const queryId = runningQueryId.current;
    if (!queryId) return;
    requestCancel(
      { serverId: tab.serverId, database: tab.database, queryId },
      {
        onError: error => toast.error(errorMessage(error)),
      },
    );
  }, [tab.serverId, tab.database, requestCancel]);

  const loadMore = useCallback(async () => {
    if (!run || !run.result.hasMore || isLoadingMore) return;

    setIsLoadingMore(true);
    try {
      // Sem onMessage de propósito: carregar mais reexecuta a mesma query e
      // reemitiria todos os RAISE, duplicando o log sem valor nenhum.
      const page = await executeQuery.mutateAsync({
        serverId: tab.serverId,
        database: tab.database,
        query: run.query,
        options: {
          offset: run.result.rows.length,
          countTotal: false,
          schema: tab.schema,
        },
      });
      appendRows(tab.id, page);
    } catch (error) {
      toast.error(errorMessage(error));
    } finally {
      setIsLoadingMore(false);
    }
  }, [
    run,
    isLoadingMore,
    tab.id,
    tab.serverId,
    tab.database,
    tab.schema,
    executeQuery,
    appendRows,
  ]);

  // Exportação: o grid tem só a primeira página, então a mesma query é
  // reexecutada sem limite. Sem onMessage, como no loadMore: reemitir os RAISE
  // duplicaria o log sem valor nenhum.
  const fetchAllRows = useCallback(async () => {
    if (!run) return [];

    const result = await executeQuery.mutateAsync({
      serverId: tab.serverId,
      database: tab.database,
      query: run.query,
      options: { unlimited: true, countTotal: false, schema: tab.schema },
    });
    return result.rows;
  }, [run, tab.serverId, tab.database, tab.schema, executeQuery]);

  const save = useCallback(
    async (changes: SaveRowChanges) => {
      const editable = run?.result.editableInfo;
      if (!editable) return;

      const base = { serverId: tab.serverId, database: tab.database, editable };

      try {
        const affected = await persistRowChanges(changes, {
          saveAll: supportsAtomicSave
            ? all =>
                saveRowChangesMutation.mutateAsync({ ...base, changes: all })
            : undefined,
          deleteRows: pkValues =>
            deleteRowsMutation.mutateAsync({ ...base, pkValues }),
          insertRows: rows => insertRowsMutation.mutateAsync({ ...base, rows }),
          applyEdits: edits =>
            applyEditsMutation.mutateAsync({ ...base, edits }),
        });
        toast.success(`${affected} linhas alteradas`);
        await executeRun(run.query);
      } catch (error) {
        toast.error(errorMessage(error));
        throw error; // let ResultsTable keep the pending changes for retry
      }
    },
    [
      run,
      tab.serverId,
      tab.database,
      applyEditsMutation,
      insertRowsMutation,
      deleteRowsMutation,
      saveRowChangesMutation,
      supportsAtomicSave,
      executeRun,
    ],
  );

  // Executar outra vez troca o resultado e, com ele, a grade: com alterações
  // pendentes, pergunta antes. O `save` reexecuta a query por dentro, sem
  // passar por aqui.
  const { guard, dialogProps: pendingDialogProps } = usePendingChangesGuard(
    tab.id,
    run?.result.columns ?? NO_COLUMNS,
    save,
  );
  const runQuery = useCallback(
    (query: string) => guard('run', () => void executeRun(query)),
    [guard, executeRun],
  );

  // Identidade estável: o `useCodeMirror` reconfigura o editor quando o `onChange` muda,
  // e isso aconteceria a cada tecla.
  const setContent = useCallback(
    (content: string) => setQueryContent(tab.id, content),
    [tab.id, setQueryContent],
  );

  const clearLog = useCallback(
    () => clearLogInStore(tab.id),
    [tab.id, clearLogInStore],
  );

  const setBottomTab = useCallback(
    (next: BottomTab) => setBottomTabInStore(tab.id, next),
    [tab.id, setBottomTabInStore],
  );

  const unreadMessages = useMemo(() => {
    const total = (log ?? []).reduce(
      (count, entry) => count + entry.messages.length,
      0,
    );
    return Math.max(0, total - seenCount);
  }, [log, seenCount]);

  return {
    result: run?.result ?? null,
    isRunning: executeQuery.isPending && !isLoadingMore,
    // Sem a capability (banco sem cancelamento, ou ainda carregando), o
    // Executar só espera, como antes
    cancelRun: supportsCancel ? cancelRun : undefined,
    isCancelling: cancelQueryMutation.isPending,
    isLoadingMore,
    supportsSql,
    placeholder: PLACEHOLDERS[dbType] ?? PLACEHOLDERS.postgres,
    serverName: server?.name ?? '',
    dbType,
    sqlCompletion,
    setContent,
    executeRun: runQuery,
    loadMore,
    save,
    pendingDialogProps,
    fetchAllRows,
    log: log ?? EMPTY_LOG,
    unreadMessages,
    clearLog,
    bottomTab,
    setBottomTab,
  };
};
