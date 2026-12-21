import { useCallback, useEffect, useMemo, useState } from 'react';
import toast from 'react-hot-toast';
import type { SortSpec } from '@/api/types/browse.types';
import { useHiddenColumnsReset } from '@/components/column-selector/use-hidden-columns-reset';
import { sqlFragmentContext } from '@/components/query-editor/query-editor/sql-completion/sql-fragment-context';
import type { SaveRowChanges } from '@/components/results-table/results-table.types';
import { usePendingChangesGuard } from '@/components/results-table/use-pending-changes-guard';
import { errorMessage } from '@/lib/error-message';
import { useShortcuts } from '@/lib/keybindings/use-shortcuts';
import { persistRowChanges } from '@/lib/persist-row-changes';
import {
  useApplyRowEdits,
  useDeleteRows,
  useInsertRows,
  useSaveRowChanges,
} from '@/queries/use-apply-row-edits';
import { useCapabilities } from '@/queries/use-capabilities';
import { useColumnDefaults } from '@/queries/use-column-defaults';
import { useServers } from '@/queries/use-servers';
import { useFetchAllTableData, useTableData } from '@/queries/use-table-data';
import { useSqlCompletion } from '@/features/query-editor/use-sql-completion';
import { useTabsStore, type BrowseTab } from '@/stores/tabs-store';
import { useValuePanelStore } from '@/stores/value-panel-store';

export const useTableBrowser = (tab: BrowseTab) => {
  const setBrowseSort = useTabsStore(state => state.setBrowseSort);
  const setBrowseWhere = useTabsStore(state => state.setBrowseWhere);
  const setBrowseHiddenColumns = useTabsStore(
    state => state.setBrowseHiddenColumns,
  );
  const applyEditsMutation = useApplyRowEdits();
  const insertRowsMutation = useInsertRows();
  const deleteRowsMutation = useDeleteRows();
  const saveRowChangesMutation = useSaveRowChanges();
  const fetchAllMutation = useFetchAllTableData();
  const { data: capabilities } = useCapabilities(tab.serverId);
  // Servidor da aba: nome e banco para o breadcrumb da toolbar.
  const { data: servers } = useServers();
  const server = servers?.find(item => item.id === tab.serverId);
  const supportsSql = capabilities?.supportsSql === true;
  // Sem saber ainda (capabilities carregando), grava em etapas separadas
  const supportsAtomicSave = capabilities?.supportsAtomicSave === true;
  const isValuePanelOpen = useValuePanelStore(state => state.isOpen);
  const toggleValuePanel = useValuePanelStore(state => state.toggleOpen);
  const setValuePanelOpen = useValuePanelStore(state => state.setOpen);

  const [draftWhere, setDraftWhere] = useState(tab.whereExpr);

  // Autocomplete do filtro: o mesmo do editor de query, com a tabela aberta como
  // contexto implícito — o texto do filtro não tem `FROM` para a varredura achar.
  const sqlCompletion = useSqlCompletion({
    serverId: tab.serverId,
    database: tab.database,
    defaultSchema: tab.schema ?? null,
    enabled: supportsSql,
  });
  const whereCompletionExtensions = useMemo(
    () => [
      sqlCompletion.prefetch,
      sqlFragmentContext({
        tables: [{ table: tab.table, schemaHint: tab.schema ?? undefined }],
        clause: 'where',
      }),
    ],
    [sqlCompletion.prefetch, tab.table, tab.schema],
  );

  useEffect(() => {
    setDraftWhere(tab.whereExpr);
  }, [tab.id, tab.whereExpr]);

  const data = useTableData({
    serverId: tab.serverId,
    database: tab.database,
    schema: tab.schema,
    table: tab.table,
    whereExpr: tab.whereExpr,
    sort: tab.sort,
  });
  const { refetch } = data;
  // Colunas com DEFAULT/serial/identity: duplicar e exportar SQL as respeitam
  const defaultColumns = useColumnDefaults(
    tab.serverId,
    tab.database,
    data.editableInfo,
  );

  // Persist deletes, inserts and edits together. Each mutation invalidates the
  // browse query, so the table only reflects changes once the backend confirms.
  const save = useCallback(
    async (changes: SaveRowChanges) => {
      const editable = data.editableInfo;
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
      } catch (error) {
        toast.error(errorMessage(error));
        throw error; // let ResultsTable keep the pending changes for retry
      }
    },
    [
      data.editableInfo,
      tab.serverId,
      tab.database,
      applyEditsMutation,
      insertRowsMutation,
      deleteRowsMutation,
      saveRowChangesMutation,
      supportsAtomicSave,
    ],
  );

  // Ordenar, filtrar e recarregar trocam os dados da grade: com alterações
  // pendentes, perguntam antes (salvar, descartar ou cancelar).
  const { guard, dialogProps: pendingDialogProps } = usePendingChangesGuard(
    tab.id,
    data.columns,
    save,
  );

  // The sort the backend is effectively applying: an explicit single-column
  // choice, or the PK-desc default (derived so the header can show it).
  const defaultSortColumn = data.editableInfo?.primaryKeyColumns[0];
  const activeSort = useMemo<SortSpec | null>(
    () =>
      tab.sort[0] ??
      (defaultSortColumn
        ? { column: defaultSortColumn, direction: 'desc' }
        : null),
    [tab.sort, defaultSortColumn],
  );

  // Header click: sort by a single column. Re-clicking the active column flips
  // its direction; a new column starts ascending.
  const setSort = useCallback(
    (column: string) => {
      // Same column → flip direction; new column → start ascending.
      const direction: SortSpec['direction'] =
        activeSort?.column === column && activeSort.direction === 'asc'
          ? 'desc'
          : 'asc';

      guard('sort', () => setBrowseSort(tab.id, [{ column, direction }]));
    },
    [activeSort, tab.id, setBrowseSort, guard],
  );

  // O filtro passa o texto que acabou de executar; sem argumento (recarregar, Cmd+R),
  // vale o rascunho.
  const applyWhere = useCallback(
    (expr: string = draftWhere) => {
      const next = expr.trim();
      // No Cancelar, o texto digitado fica no campo, sem ser aplicado
      if (next !== tab.whereExpr) {
        guard('filter', () => setBrowseWhere(tab.id, next));
      } else {
        guard('reload', () => void refetch());
      }
    },
    [draftWhere, tab.id, tab.whereExpr, setBrowseWhere, refetch, guard],
  );

  const resetWhere = useCallback(() => {
    setDraftWhere(tab.whereExpr);
  }, [tab.whereExpr]);

  const hiddenColumns = useMemo(
    () => new Set(tab.hiddenColumns),
    [tab.hiddenColumns],
  );

  const setHiddenColumns = useCallback(
    (cols: string[]) => setBrowseHiddenColumns(tab.id, cols),
    [tab.id, setBrowseHiddenColumns],
  );

  // Uma nova query (conjunto de colunas diferente) limpa as colunas ocultas.
  const resetHiddenColumns = useCallback(
    () => setBrowseHiddenColumns(tab.id, []),
    [tab.id, setBrowseHiddenColumns],
  );
  useHiddenColumnsReset(
    tab.id,
    data.columns,
    tab.hiddenColumns.length,
    resetHiddenColumns,
  );

  // Cmd/Ctrl+R applies the draft WHERE (if dirty) and reloads table data.
  useShortcuts({ 'table.applyFilter': () => applyWhere() });

  // Cmd/Ctrl+I ("inspecionar") alterna o painel de valor; F7 é o mesmo toggle
  // de painéis do DBeaver. Fica aqui, e não no ResultsTable, porque o painel
  // só existe na aba de tabela — e só a aba ativa está montada.
  //
  // Fase de captura: dentro do CodeMirror do próprio painel o Mod-i é
  // "selecionar nó pai" e consumiria a tecla antes de chegar à janela.
  useShortcuts(
    {
      'table.toggleValuePanel': event => {
        event.stopPropagation();
        toggleValuePanel();
      },
    },
    { capture: true, ignoreRepeat: true },
  );

  const closeValuePanel = useCallback(
    () => setValuePanelOpen(false),
    [setValuePanelOpen],
  );

  // Exportação: a grade mostra uma página por vez, então o arquivo é montado a
  // partir de uma busca sem limite, com o mesmo filtro e a mesma ordenação.
  const fetchAllRows = useCallback(async () => {
    const result = await fetchAllMutation.mutateAsync({
      serverId: tab.serverId,
      database: tab.database,
      schema: tab.schema,
      table: tab.table,
      whereExpr: tab.whereExpr,
      sort: tab.sort,
    });
    return result.rows;
  }, [
    fetchAllMutation,
    tab.serverId,
    tab.database,
    tab.schema,
    tab.table,
    tab.whereExpr,
    tab.sort,
  ]);

  return {
    ...data,
    defaultColumns,
    activeSort,
    hiddenColumns,
    draftWhere,
    setDraftWhere,
    applyWhere,
    resetWhere,
    supportsSql,
    whereCompletionSource: sqlCompletion.source,
    whereCompletionExtensions,
    serverName: server?.name ?? '',
    dbType: server?.dbType,
    setSort,
    setHiddenColumns,
    save,
    pendingDialogProps,
    fetchAllRows,
    isValuePanelOpen,
    toggleValuePanel,
    closeValuePanel,
  };
};
