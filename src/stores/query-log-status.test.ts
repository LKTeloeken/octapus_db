import { beforeEach, describe, expect, it } from 'vitest';
import { useQueryResultsStore } from './query-results-store';
import { clampZoom } from './ui-store';

describe('estado da execução no log', () => {
  beforeEach(() => useQueryResultsStore.getState().clearLog('tab'));

  const entry = () => useQueryResultsStore.getState().logs.get('tab')?.[0];

  it('a entrada nasce rodando e fecha com o desfecho', () => {
    const { startLogEntry, finishLogEntry } = useQueryResultsStore.getState();
    const id = startLogEntry('tab', 'select pg_sleep(5)');
    expect(entry()).toMatchObject({ status: 'running', finishedAt: null });

    finishLogEntry('tab', id, 'error');
    expect(entry()?.status).toBe('error');
    expect(entry()?.finishedAt).toBeGreaterThanOrEqual(entry()!.startedAt);
  });

  it('fechar uma entrada que o Limpar já levou não recria o log', () => {
    const { startLogEntry, finishLogEntry, clearLog } =
      useQueryResultsStore.getState();
    const id = startLogEntry('tab', 'select 1');
    clearLog('tab');
    finishLogEntry('tab', id, 'done');
    expect(useQueryResultsStore.getState().logs.has('tab')).toBe(false);
  });
});

describe('clampZoom', () => {
  it('fica entre 50% e 200%, em passos de 10%', () => {
    expect(clampZoom(1.1 + 0.1)).toBe(1.2);
    expect(clampZoom(0.3)).toBe(0.5);
    expect(clampZoom(9)).toBe(2);
    expect(clampZoom(Number.NaN)).toBe(1);
  });
});
