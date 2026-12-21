import { describe, expect, it } from 'vitest';
import type { SavedQuery } from '@/api/types/saved-query.types';
import type { Server } from '@/api/types/server.types';
import {
  appendToEditor,
  filterSavedQueries,
  resolveQueryTarget,
} from './saved-query-list';

const saved = (patch: Partial<SavedQuery>): SavedQuery => ({
  id: 1,
  name: 'Pedidos de hoje',
  query: 'select * from orders',
  dbType: 'postgres',
  serverId: null,
  database: null,
  createdAt: 0,
  updatedAt: 0,
  ...patch,
});

const server = (patch: Partial<Server>): Server =>
  ({
    id: 1,
    name: 'local',
    dbType: 'postgres',
    defaultDatabase: null,
    ...patch,
  }) as Server;

describe('filterSavedQueries', () => {
  const queries = [
    saved({ id: 1, name: 'Sessões ativas', dbType: 'redis', query: 'SCAN 0' }),
    saved({ id: 2, name: 'Pedidos de hoje' }),
    saved({ id: 3, name: 'Clientes', query: 'select * from customers' }),
  ];

  it('sem busca, traz tudo com as do banco da aba primeiro', () => {
    const ids = filterSavedQueries(queries, '', 'postgres').map(
      item => item.saved.id,
    );
    expect(ids).toEqual([2, 3, 1]);
  });

  it('sem aba ativa, mantém a ordem do backend', () => {
    const items = filterSavedQueries(queries, '', null);
    expect(items.map(item => item.saved.id)).toEqual([1, 2, 3]);
    expect(items.every(item => item.compatible)).toBe(true);
  });

  it('busca pelo nome e também pelo texto da consulta', () => {
    expect(
      filterSavedQueries(queries, 'pedidos', null).map(item => item.saved.id),
    ).toEqual([2]);
    expect(
      filterSavedQueries(queries, 'customers', null).map(item => item.saved.id),
    ).toEqual([3]);
    expect(filterSavedQueries(queries, 'zzz', null)).toEqual([]);
  });
});

describe('resolveQueryTarget', () => {
  const servers = [
    server({ id: 1, dbType: 'postgres', defaultDatabase: 'app' }),
    server({ id: 2, dbType: 'redis' }),
    server({ id: 3, dbType: 'postgres', defaultDatabase: 'erp' }),
  ];

  it('abre no banco da aba ativa quando o tipo é o mesmo', () => {
    expect(
      resolveQueryTarget(saved({ serverId: 3, database: 'erp' }), servers, {
        serverId: 1,
        database: 'loja',
        schema: 'public',
        dbType: 'postgres',
      }),
    ).toEqual({ serverId: 1, database: 'loja', schema: 'public' });
  });

  it('com aba de outro tipo, volta ao servidor de origem', () => {
    expect(
      resolveQueryTarget(saved({ serverId: 3, database: 'fiscal' }), servers, {
        serverId: 2,
        database: '0',
        schema: null,
        dbType: 'redis',
      }),
    ).toEqual({ serverId: 3, database: 'fiscal', schema: null });
  });

  it('sem origem, usa o primeiro servidor do tipo e o database padrão', () => {
    expect(resolveQueryTarget(saved({}), servers, null)).toEqual({
      serverId: 1,
      database: 'app',
      schema: null,
    });
    expect(
      resolveQueryTarget(saved({ dbType: 'redis' }), servers, null),
    ).toEqual({ serverId: 2, database: '0', schema: null });
  });

  it('sem servidor do tipo, não há onde abrir', () => {
    expect(
      resolveQueryTarget(saved({ dbType: 'mongodb' }), servers, null),
    ).toBeNull();
  });
});

describe('appendToEditor', () => {
  it('editor vazio recebe só a consulta', () => {
    expect(appendToEditor('  \n', 'select 1')).toBe('select 1');
  });

  it('separa do que já existe por uma linha em branco', () => {
    expect(appendToEditor('select 0;\n\n\n', 'select 1')).toBe(
      'select 0;\n\nselect 1',
    );
  });
});
