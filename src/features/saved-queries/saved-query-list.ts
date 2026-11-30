import type { SavedQuery } from '@/api/types/saved-query.types';
import type { DatabaseType, Server } from '@/api/types/server.types';
import { DEFAULT_DATABASES } from '@/lib/db-defaults';
import { fuzzyMatch } from '@/lib/fuzzy';

export interface SavedQueryItem {
  saved: SavedQuery;
  /** Índices do nome que casaram com a busca, para o destaque */
  indices: number[];
  /** Mesmo tipo de banco da aba ativa (ou não há aba para comparar) */
  compatible: boolean;
}

/**
 * As consultas que casam com a busca. Primeiro as do tipo de banco da aba
 * ativa (as que dá para rodar ali), depois por quão bem o nome casou e, no
 * empate, a ordem que veio do backend (mexidas por último primeiro). Busca
 * que não casa com o nome ainda vale se aparecer no texto da consulta.
 */
export function filterSavedQueries(
  queries: SavedQuery[],
  search: string,
  activeDbType: DatabaseType | null,
): SavedQueryItem[] {
  const needle = search.trim().toLowerCase();
  const items: (SavedQueryItem & { score: number; order: number })[] = [];

  queries.forEach((saved, order) => {
    const match = fuzzyMatch(needle, saved.name);
    const inText = needle !== '' && saved.query.toLowerCase().includes(needle);
    if (!match.matched && !inText) return;
    items.push({
      saved,
      indices: match.matched ? match.indices : [],
      compatible: activeDbType === null || saved.dbType === activeDbType,
      score: match.matched ? match.score : 0,
      order,
    });
  });

  return items
    .sort(
      (a, b) =>
        Number(b.compatible) - Number(a.compatible) ||
        b.score - a.score ||
        a.order - b.order,
    )
    .map(({ saved, indices, compatible }) => ({ saved, indices, compatible }));
}

export interface QueryTarget {
  serverId: number;
  database: string;
  schema: string | null;
}

/**
 * Onde abrir uma consulta salva numa aba nova: no banco da aba ativa quando
 * o tipo é o mesmo; senão no servidor de onde ela veio (se ainda existe);
 * senão no primeiro servidor daquele tipo. `null`: não há onde rodar.
 */
export function resolveQueryTarget(
  saved: SavedQuery,
  servers: Server[],
  active: (QueryTarget & { dbType: DatabaseType | null }) | null,
): QueryTarget | null {
  if (active && active.dbType === saved.dbType) {
    return {
      serverId: active.serverId,
      database: active.database,
      schema: active.schema,
    };
  }
  const origin = servers.find(
    server => server.id === saved.serverId && server.dbType === saved.dbType,
  );
  const server =
    origin ?? servers.find(candidate => candidate.dbType === saved.dbType);
  if (!server) return null;
  return {
    serverId: server.id,
    database:
      (origin && saved.database) ||
      server.defaultDatabase ||
      DEFAULT_DATABASES[server.dbType],
    schema: null,
  };
}

/** Junta a consulta salva ao que já está no editor, separada por uma linha */
export function appendToEditor(current: string, query: string): string {
  const base = current.replace(/\s+$/, '');
  return base === '' ? query : `${base}\n\n${query}`;
}
