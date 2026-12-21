import { Delete02Icon, Search01Icon } from '@hugeicons/core-free-icons';
import { HugeiconsIcon } from '@hugeicons/react';
import { useEffect, useRef } from 'react';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog';
import { Kbd } from '@/components/ui/kbd';
import { HighlightedLabel } from '@/features/command-palette/highlighted-label';
import { DB_TYPE_ICONS, DB_TYPE_LABELS } from '@/lib/db-defaults';
import { isMac } from '@/lib/platform';
import { cn } from '@/lib/utils';
import { useSavedQueriesDialog } from './use-saved-queries-dialog';

/** Primeira linha não vazia da consulta, para a linha de baixo do item */
const preview = (query: string) =>
  query
    .split('\n')
    .map(line => line.trim())
    .find(Boolean) ?? '';

/**
 * Seletor de consultas salvas, no molde da paleta de comandos: campo de
 * busca em cima, lista embaixo, tudo pelo teclado.
 */
export function SavedQueriesDialog() {
  const dialog = useSavedQueriesDialog();
  const {
    items,
    activeIndex,
    confirmingId,
    openInNewTab,
    insertInEditor,
    move,
  } = dialog;
  const listRef = useRef<HTMLDivElement>(null);

  // O item do cursor fica à vista ao navegar pelas setas
  useEffect(() => {
    listRef.current
      ?.querySelector('[aria-selected="true"]')
      ?.scrollIntoView({ block: 'nearest' });
  }, [activeIndex]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    const active = items[activeIndex]?.saved;
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      move(1);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      move(-1);
    } else if (event.key === 'Enter' && active) {
      event.preventDefault();
      if (confirmingId === active.id) dialog.confirmDelete(active);
      else if (event.metaKey || event.ctrlKey) insertInEditor(active);
      else openInNewTab(active);
    } else if (event.key === 'Escape' && confirmingId !== null) {
      // O primeiro Esc só desiste de excluir; o segundo fecha o seletor
      event.preventDefault();
      event.stopPropagation();
      dialog.cancelDelete();
    }
  };

  return (
    <Dialog open onOpenChange={next => !next && dialog.close()}>
      <DialogContent
        showCloseButton={false}
        onKeyDown={onKeyDown}
        className="top-[112px] translate-y-0 gap-0 overflow-hidden rounded-xl border-glass-border bg-glass p-0 shadow-glass backdrop-blur-[24px] backdrop-saturate-[1.4] reduced-transparency:bg-surface-3 reduced-transparency:backdrop-blur-none sm:max-w-[640px]"
      >
        <DialogTitle className="sr-only">Consultas salvas</DialogTitle>
        <DialogDescription className="sr-only">
          Buscar uma consulta salva e abrir numa aba ou inserir no editor
        </DialogDescription>

        <div className="flex h-14 items-center gap-3 border-b border-line-subtle pr-3.5 pl-[18px]">
          <HugeiconsIcon
            icon={Search01Icon}
            className="size-[18px] shrink-0 text-fg-subtle"
          />
          <input
            autoFocus
            value={dialog.search}
            onChange={event => dialog.changeSearch(event.target.value)}
            placeholder="Buscar consultas salvas…"
            aria-label="Buscar consultas salvas"
            spellCheck={false}
            className="h-full w-full min-w-0 bg-transparent text-[16px] text-fg outline-hidden placeholder:text-fg-subtle"
          />
        </div>

        <div
          ref={listRef}
          role="listbox"
          aria-label="Consultas salvas"
          className="max-h-96 overflow-x-hidden overflow-y-auto px-2 pt-1 pb-2 scrollbar-thin"
        >
          {items.length === 0 ? (
            <div className="py-8 text-center text-body text-fg-subtle">
              {dialog.isLoading
                ? 'Carregando…'
                : dialog.hasAny
                  ? 'Nenhuma consulta com esse nome.'
                  : 'Nenhuma consulta salva ainda. Salve a do editor pela barra da aba de consulta.'}
            </div>
          ) : (
            items.map(({ saved, indices, compatible }, index) => {
              const isActive = index === activeIndex;
              const confirming = confirmingId === saved.id;
              return (
                <div
                  key={saved.id}
                  role="option"
                  aria-selected={isActive}
                  className={cn(
                    'group relative flex h-12 w-full cursor-default items-center gap-2.5 rounded-md px-2.5 select-none',
                    isActive &&
                      'bg-active before:absolute before:top-2.5 before:bottom-2.5 before:left-0 before:w-[3px] before:rounded-full before:bg-tinta',
                  )}
                  onMouseMove={() => dialog.setActiveIndex(index)}
                  // O foco fica no campo de busca (teclas tratadas no
                  // diálogo); a linha só precisa responder se focada
                  tabIndex={-1}
                  onKeyDown={event => {
                    if (event.key === ' ' && !confirming) openInNewTab(saved);
                  }}
                  onClick={() => !confirming && openInNewTab(saved)}
                >
                  <span className="flex size-7 shrink-0 items-center justify-center rounded-[7px] bg-hover shadow-[inset_0_0_0_1px_var(--line-subtle)]">
                    <img
                      src={DB_TYPE_ICONS[saved.dbType]}
                      alt={DB_TYPE_LABELS[saved.dbType]}
                      className={cn('size-4', !compatible && 'opacity-60')}
                    />
                  </span>
                  <span className="flex min-w-0 flex-1 flex-col">
                    <span className="truncate text-body">
                      <HighlightedLabel text={saved.name} indices={indices} />
                    </span>
                    <span className="truncate font-mono text-small text-fg-subtle">
                      {preview(saved.query)}
                    </span>
                  </span>
                  {confirming ? (
                    <span className="flex shrink-0 items-center gap-1">
                      <Button
                        variant="destructive"
                        size="xs"
                        disabled={dialog.isDeleting}
                        onClick={event => {
                          event.stopPropagation();
                          dialog.confirmDelete(saved);
                        }}
                      >
                        {dialog.isDeleting ? 'Excluindo…' : 'Excluir'}
                      </Button>
                      <Button
                        variant="ghost"
                        size="xs"
                        onClick={event => {
                          event.stopPropagation();
                          dialog.cancelDelete();
                        }}
                      >
                        Cancelar
                      </Button>
                    </span>
                  ) : (
                    <Button
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Excluir a consulta ${saved.name}`}
                      className={cn(
                        'shrink-0 opacity-0 group-hover:opacity-100 focus-visible:opacity-100',
                        isActive && 'opacity-100',
                      )}
                      onClick={event => {
                        event.stopPropagation();
                        dialog.askDelete(saved.id);
                      }}
                    >
                      <HugeiconsIcon icon={Delete02Icon} />
                    </Button>
                  )}
                </div>
              );
            })
          )}
        </div>

        {items.length > 0 && (
          <div className="flex h-9 items-center gap-4 border-t border-line-subtle px-3.5 text-small text-fg-muted">
            <span className="flex items-center gap-1.5">
              <Kbd>↵</Kbd> Abrir em nova aba
            </span>
            {dialog.canInsert && (
              <span className="flex items-center gap-1.5">
                <Kbd>{isMac ? '⌘↵' : 'Ctrl+↵'}</Kbd> Inserir no editor
              </span>
            )}
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
