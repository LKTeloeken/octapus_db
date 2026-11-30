import { create } from 'zustand';
import type { SortSpec } from '@/api/types/browse.types';
import type { CatalogObjectRef } from '@/api/types/catalog.types';
import { encodeNodeId } from '@/lib/node-ref';
import { usePendingChangesStore } from './pending-changes-store';

/**
 * Tabs hold only identity + intent. Data, loading and errors live in the
 * React Query layer (queries/) — never here.
 */
interface TabBase {
  id: string;
  title: string;
  serverId: number;
  database: string;
}

export interface QueryTab extends TabBase {
  kind: 'query';
  /** Schema padrão do editor SQL; null mantém o search_path do servidor. */
  schema: string | null;
  /** Editor text */
  content: string;
  /** Nomes das colunas ocultas no front (só renderização, não muda o query) */
  hiddenColumns: string[];
  /**
   * Consulta salva que esta aba abriu (ou em que foi salva): salvar de novo
   * regrava a mesma, em vez de criar outra
   */
  savedQueryId?: number | null;
}

export interface BrowseTab extends TabBase {
  kind: 'browse';
  /** null for databases without schemas (Mongo/Redis) */
  schema: string | null;
  table: string;
  /** Applied Postgres WHERE expression; empty means no filter */
  whereExpr: string;
  sort: SortSpec[];
  /** Nomes das colunas ocultas no front (só renderização, não muda o query) */
  hiddenColumns: string[];
}

/**
 * A definição de um objeto do catálogo (índice, função, view…): só leitura,
 * com destaque de sintaxe. Guarda o objeto, não o texto — o texto vem do
 * catálogo ao abrir e volta certo depois de reiniciar o app.
 */
export interface DefinitionTab extends TabBase {
  kind: 'definition';
  /** Schema do objeto (null no banco sem schema), para o "Abrir em aba de query" */
  schema: string | null;
  target: CatalogObjectRef;
}

export type WorkspaceTab = QueryTab | BrowseTab | DefinitionTab;

/** Uma aba de definição por objeto: abrir de novo só a ativa */
export const definitionTabId = (
  serverId: number,
  database: string,
  target: CatalogObjectRef,
) =>
  [
    'definition',
    serverId,
    database,
    target.kind,
    target.schema,
    target.table ?? '',
    target.name,
    target.signature ?? '',
  ]
    .map(part => encodeURIComponent(String(part)))
    .join('|');

interface TabsState {
  tabs: Map<string, WorkspaceTab>;
  activeTabId: string | null;

  openQueryTab: (params: {
    serverId: number;
    database: string;
    schema?: string | null;
    title?: string;
    content?: string;
    savedQueryId?: number | null;
  }) => string;
  openBrowseTab: (params: {
    serverId: number;
    database: string;
    schema: string | null;
    table: string;
  }) => string;
  openDefinitionTab: (params: {
    serverId: number;
    database: string;
    schema: string | null;
    target: CatalogObjectRef;
    title: string;
  }) => string;
  /** Fecha a aba e descarta as alterações pendentes dela (sem perguntar) */
  closeTab: (id: string) => void;
  /**
   * Fecha todas as abas do servidor (ex.: servidor excluído), descartando as
   * pendências delas; devolve os ids fechados
   */
  closeServerTabs: (serverId: number) => string[];
  setActiveTab: (id: string) => void;
  /** Leva a aba para a posição `toIndex` (arrastar na barra); a ordem é a do Map */
  moveTab: (id: string, toIndex: number) => void;
  setQueryContent: (id: string, content: string) => void;
  /** Liga a aba a uma consulta salva (`null` solta) e a renomeia como ela */
  setQuerySaved: (
    id: string,
    savedQueryId: number | null,
    title?: string,
  ) => void;
  setQueryHiddenColumns: (id: string, hiddenColumns: string[]) => void;
  setBrowseSort: (id: string, sort: SortSpec[]) => void;
  setBrowseWhere: (id: string, whereExpr: string) => void;
  setBrowseHiddenColumns: (id: string, hiddenColumns: string[]) => void;
}

let queryTabCounter = 0;

function patchTab<T extends WorkspaceTab>(
  tabs: Map<string, WorkspaceTab>,
  id: string,
  kind: T['kind'],
  patch: Partial<T>,
): Map<string, WorkspaceTab> {
  const tab = tabs.get(id);
  if (!tab || tab.kind !== kind) return tabs;
  return new Map(tabs).set(id, { ...tab, ...patch });
}

export const useTabsStore = create<TabsState>((set, get) => ({
  tabs: new Map(),
  activeTabId: null,

  openQueryTab: ({
    serverId,
    database,
    schema,
    title,
    content,
    savedQueryId,
  }) => {
    const id = `query|${serverId}|${database}|${++queryTabCounter}|${Date.now()}`;
    const tab: QueryTab = {
      id,
      kind: 'query',
      title: title ?? database,
      serverId,
      database,
      schema: schema ?? null,
      content: content ?? '',
      hiddenColumns: [],
      savedQueryId: savedQueryId ?? null,
    };

    set(state => ({
      tabs: new Map(state.tabs).set(id, tab),
      activeTabId: id,
    }));

    return id;
  },

  openBrowseTab: ({ serverId, database, schema, table }) => {
    const id = encodeNodeId({
      serverId,
      database,
      schema: schema ?? undefined,
      table,
    });

    // One browse tab per table — re-opening just activates it
    if (get().tabs.has(id)) {
      set({ activeTabId: id });
      return id;
    }

    const tab: BrowseTab = {
      id,
      kind: 'browse',
      title: table,
      serverId,
      database,
      schema,
      table,
      whereExpr: '',
      sort: [],
      hiddenColumns: [],
    };

    set(state => ({
      tabs: new Map(state.tabs).set(id, tab),
      activeTabId: id,
    }));

    return id;
  },

  openDefinitionTab: ({ serverId, database, schema, target, title }) => {
    const id = definitionTabId(serverId, database, target);
    if (get().tabs.has(id)) {
      set({ activeTabId: id });
      return id;
    }

    const tab: DefinitionTab = {
      id,
      kind: 'definition',
      title,
      serverId,
      database,
      schema,
      target,
    };
    set(state => ({
      tabs: new Map(state.tabs).set(id, tab),
      activeTabId: id,
    }));
    return id;
  },

  closeTab: id => {
    set(state => {
      const order = Array.from(state.tabs.keys());
      const closedIndex = order.indexOf(id);
      if (closedIndex === -1) return state;

      const tabs = new Map(state.tabs);
      tabs.delete(id);

      let activeTabId = state.activeTabId;
      if (activeTabId === id) {
        const remaining = Array.from(tabs.keys());
        activeTabId =
          remaining[Math.min(closedIndex, remaining.length - 1)] ?? null;
      }

      return { tabs, activeTabId };
    });
    // As pendências da grade são da aba: sem ela, não há onde salvá-las.
    usePendingChangesStore.getState().clear(id);
  },

  closeServerTabs: serverId => {
    const state = get();
    const order = Array.from(state.tabs.keys());
    const closed = order.filter(
      id => state.tabs.get(id)?.serverId === serverId,
    );
    if (closed.length === 0) return closed;

    const tabs = new Map(state.tabs);
    for (const id of closed) tabs.delete(id);

    let activeTabId = state.activeTabId;
    if (activeTabId !== null && closed.includes(activeTabId)) {
      // Mesma regra do closeTab: ativa a aba que passa a ocupar a posição da
      // ativa — ou seja, quantas das que ficaram vinham antes dela.
      const position = order
        .slice(0, order.indexOf(activeTabId))
        .filter(id => tabs.has(id)).length;
      const remaining = Array.from(tabs.keys());
      activeTabId = remaining[Math.min(position, remaining.length - 1)] ?? null;
    }

    set({ tabs, activeTabId });
    const { clear: clearPending } = usePendingChangesStore.getState();
    for (const id of closed) clearPending(id);
    return closed;
  },

  setActiveTab: id => {
    if (get().tabs.has(id)) set({ activeTabId: id });
  },

  moveTab: (id, toIndex) => {
    set(state => {
      const entries = Array.from(state.tabs.entries());
      const from = entries.findIndex(([key]) => key === id);
      const to = Math.min(Math.max(toIndex, 0), entries.length - 1);
      if (from === -1 || from === to) return state;
      const [moved] = entries.splice(from, 1);
      entries.splice(to, 0, moved);
      return { tabs: new Map(entries) };
    });
  },

  setQuerySaved: (id, savedQueryId, title) => {
    set(state => ({
      tabs: patchTab<QueryTab>(state.tabs, id, 'query', {
        savedQueryId,
        ...(title ? { title } : {}),
      }),
    }));
  },

  setQueryContent: (id, content) => {
    set(state => ({
      tabs: patchTab<QueryTab>(state.tabs, id, 'query', { content }),
    }));
  },

  setQueryHiddenColumns: (id, hiddenColumns) => {
    set(state => ({
      tabs: patchTab<QueryTab>(state.tabs, id, 'query', { hiddenColumns }),
    }));
  },

  setBrowseSort: (id, sort) => {
    set(state => ({
      tabs: patchTab<BrowseTab>(state.tabs, id, 'browse', { sort }),
    }));
  },

  setBrowseWhere: (id, whereExpr) => {
    set(state => ({
      tabs: patchTab<BrowseTab>(state.tabs, id, 'browse', { whereExpr }),
    }));
  },

  setBrowseHiddenColumns: (id, hiddenColumns) => {
    set(state => ({
      tabs: patchTab<BrowseTab>(state.tabs, id, 'browse', { hiddenColumns }),
    }));
  },
}));

export const useActiveTab = (): WorkspaceTab | null =>
  useTabsStore(state =>
    state.activeTabId ? (state.tabs.get(state.activeTabId) ?? null) : null,
  );
