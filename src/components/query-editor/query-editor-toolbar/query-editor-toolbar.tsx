import { HugeiconsIcon } from '@hugeicons/react';
import {
  Bookmark02Icon,
  BookmarkAdd02Icon,
  FolderOpenIcon,
  PlayIcon,
  ServerStack01Icon,
  StopIcon,
} from '@hugeicons/core-free-icons';
import { memo, useEffect, useRef, useState, type FC } from 'react';
import { Button } from '@/components/ui/button';
import { Kbd } from '@/components/ui/kbd';
import { Spinner } from '@/components/ui/spinner';
import { Tooltip } from '@/components/ui/tooltip/tooltip';
import { DB_TYPE_TEXT_COLOR } from '@/lib/db-defaults';
import { useShortcutLabel } from '@/lib/keybindings/use-shortcuts';
import { cn } from '@/lib/utils';
import type { QueryEditorToolbarProps } from './query-editor-toolbar.types';

/**
 * Conta as partidas da consulta (repouso → rodando): cada uma remonta o anel
 * do jato de tinta, pelo botão ou pelo atalho.
 */
function useInkJets(isLoading: boolean) {
  const [jets, setJets] = useState(0);
  const was = useRef(isLoading);
  useEffect(() => {
    if (isLoading && !was.current) setJets(count => count + 1);
    was.current = isLoading;
  }, [isLoading]);
  return jets;
}

/**
 * Toolbar do editor (44 px): Executar é a ação primária da área (Tinta); ao
 * lado, o servidor/banco onde a consulta roda.
 */
export const QueryEditorToolbar: FC<QueryEditorToolbarProps> = memo(
  ({
    onRun,
    isLoading = false,
    onCancel,
    isCancelling = false,
    disabled = false,
    serverName,
    database,
    dbType,
    onSaveQuery,
    onOpenSavedQueries,
    isSavedQuery = false,
  }) => {
    const runKey = useShortcutLabel('editor.run');
    const saveQueryKey = useShortcutLabel('queries.save');
    const openSavedKey = useShortcutLabel('queries.open');
    const jets = useInkJets(isLoading);

    return (
      // `@container`: a dica some quando a barra (não a janela) fica estreita
      <div className="@container flex h-11 shrink-0 items-center gap-1.5 border-b border-line-subtle px-2">
        <span className="relative inline-flex shrink-0">
          {/* Jato de tinta: um anel sai do botão quando a consulta parte */}
          {jets > 0 && (
            <span
              key={jets}
              aria-hidden
              className="pointer-events-none absolute inset-0 animate-ink-jet rounded-sm ring-2 ring-tinta-text motion-reduce:hidden"
            />
          )}
          {isLoading && onCancel ? (
            <Button
              size="sm"
              variant="outline"
              onClick={onCancel}
              disabled={isCancelling}
            >
              {isCancelling ? (
                <Spinner className="size-4" />
              ) : (
                <HugeiconsIcon icon={StopIcon} />
              )}
              {isCancelling ? 'Cancelando…' : 'Cancelar'}
            </Button>
          ) : (
            <Button size="sm" onClick={onRun} disabled={disabled || isLoading}>
              {isLoading ? (
                <Spinner className="size-4" />
              ) : (
                <HugeiconsIcon icon={PlayIcon} />
              )}
              Executar
              {runKey && <Kbd variant="inverse">{runKey}</Kbd>}
            </Button>
          )}
        </span>

        <span aria-hidden className="mx-1 h-4 w-px shrink-0 bg-line" />

        <span className="inline-flex min-w-0 items-center gap-[7px] px-1 text-body text-fg">
          <HugeiconsIcon
            icon={ServerStack01Icon}
            className={cn(
              'size-[15px] shrink-0',
              dbType ? DB_TYPE_TEXT_COLOR[dbType] : 'text-fg-subtle',
            )}
          />
          <span className="truncate">{serverName}</span>
          <span className="text-fg-subtle">/</span>
          <span className="truncate">{database}</span>
        </span>

        <span className="flex-1" />

        <span className="shrink-0 pr-1 text-small text-fg-subtle @max-3xl:hidden">
          Seleção executa só o trecho
        </span>

        {onOpenSavedQueries && (
          <Tooltip
            content={
              openSavedKey
                ? `Consultas salvas (${openSavedKey})`
                : 'Consultas salvas'
            }
            position="bottom"
          >
            <Button
              variant="ghost"
              size="icon"
              aria-label="Consultas salvas"
              onClick={onOpenSavedQueries}
            >
              <HugeiconsIcon icon={FolderOpenIcon} />
            </Button>
          </Tooltip>
        )}
        {onSaveQuery && (
          <Tooltip
            content={
              (isSavedQuery ? 'Salvar a consulta' : 'Salvar como consulta') +
              (saveQueryKey ? ` (${saveQueryKey})` : '')
            }
            position="bottom"
          >
            <Button
              variant="ghost"
              size="icon"
              aria-label="Salvar consulta"
              onClick={onSaveQuery}
            >
              <HugeiconsIcon
                icon={isSavedQuery ? Bookmark02Icon : BookmarkAdd02Icon}
              />
            </Button>
          </Tooltip>
        )}
      </div>
    );
  },
);

QueryEditorToolbar.displayName = 'QueryEditorToolbar';
