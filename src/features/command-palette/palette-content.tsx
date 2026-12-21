import { OctapusAnimated } from '@/components/octapus-animated/octapus-animated';
import { useUiStore } from '@/stores/ui-store';
import {
  Layers01Icon,
  PackageIcon,
  Search01Icon,
  TableIcon,
} from '@hugeicons/core-free-icons';
import { HugeiconsIcon } from '@hugeicons/react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { useEffect, useRef, type KeyboardEvent } from 'react';
import { Badge } from '@/components/ui/badge';
import { Kbd } from '@/components/ui/kbd';
import { Spinner } from '@/components/ui/spinner';
import {
  DB_TYPE_BG_COLOR,
  DB_TYPE_LABELS,
  DB_TYPE_TEXT_COLOR,
} from '@/lib/db-defaults';
import { useShortcutLabel } from '@/lib/keybindings/use-shortcuts';
import { useDebouncedValue } from '@/lib/use-debounced-value';
import { cn } from '@/lib/utils';
import type {
  PaletteItem,
  PaletteRow,
  PaletteTarget,
  QueryCaret,
} from './command-palette.types';
import { HighlightedLabel } from './highlighted-label';
import { usePaletteNavigation } from './use-palette-navigation';

const ITEM_HEIGHT = 44;
const HEADER_HEIGHT = 30;
const OVERSCAN = 12;
/** Pausa na digitação antes de o polvo do "nenhum resultado" aparecer */
const MASCOT_DELAY_MS = 400;

interface PaletteContentProps {
  query: string;
  setQuery: (value: string) => void;
  /** Posição do cursor pedida por um item que reescreveu a busca */
  caret: QueryCaret | null;
  rows: PaletteRow[];
  hasResults: boolean;
  connectingId: string | null;
  selectItem: (item: PaletteItem) => void;
  isEmptyCache: boolean;
  /** Schema fixado com Tab — a busca fica só nas relações dele */
  pinnedSchema: string | null;
  /** Tab: fixa o schema do item ativo ou do texto digitado */
  pinSchema: (active: PaletteItem | null) => void;
  unpinSchema: () => void;
  /** A busca do catálogo está em andamento */
  isSearching: boolean;
}

const dbTypeOf = (target: PaletteTarget) =>
  target.kind === 'table' ? target.entry.dbType : target.dbType;

/** O que o Enter faz no item ativo */
const actionOf = (target: PaletteTarget) => {
  if (target.kind === 'schema') return 'Listar';
  if (target.kind === 'group' && target.schemas.total > 1)
    return 'Escolher schema';
  return 'Abrir';
};

const iconOf = (target: PaletteTarget) => {
  if (target.kind === 'schema') return PackageIcon;
  if (target.kind === 'group') return Layers01Icon;
  return TableIcon;
};

/**
 * Inner palette UI — input + virtualized result list. Rendered only while the
 * dialog is open (Radix unmounts the content on close), so the virtualizer is
 * created fresh per open, with its lifecycle tied to the scroll element. This
 * avoids a stale virtualizer rendering an empty list on reopen.
 *
 * Visual (DESIGN.md §7): vidro vem do DialogContent; o item ativo é realce
 * neutro (`--active`), nunca Tinta; o ícone da tabela leva a cor do banco.
 */
export function PaletteContent({
  query,
  setQuery,
  caret,
  rows,
  hasResults,
  connectingId,
  selectItem,
  isEmptyCache,
  pinnedSchema,
  pinSchema,
  unpinSchema,
  isSearching,
}: PaletteContentProps) {
  const parentRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const mascot = useUiStore(state => state.mascot);
  // O polvo do "nenhum resultado" só entra depois de uma pausa na digitação:
  // a cada tecla a busca vai e volta, e sem a espera ele remontava (e
  // repetia a animação) a cada letra. Uma vez em cena, continua parado
  // enquanto a pessoa segue digitando sem achar nada.
  const showMascot = useDebouncedValue(
    !hasResults && !isSearching && query.trim() !== '',
    MASCOT_DELAY_MS,
  );

  // Um item reescreveu a busca (`.orders`, `tenant_42.`): o cursor vai para
  // onde o usuário continua digitando
  useEffect(() => {
    if (!caret) return;
    inputRef.current?.focus();
    inputRef.current?.setSelectionRange(caret.position, caret.position);
  }, [caret]);

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: index =>
      rows[index]?.kind === 'header' ? HEADER_HEIGHT : ITEM_HEIGHT,
    overscan: OVERSCAN,
    getItemKey: index => rows[index]?.key ?? index,
  });

  const { activeIndex, setActiveIndex, onKeyDown } = usePaletteNavigation({
    rows,
    virtualizer,
    onSelect: row => selectItem(row.item),
    onPin: row => pinSchema(row?.item ?? null),
    onUnpin: unpinSchema,
  });
  const keys = {
    down: useShortcutLabel('palette.down'),
    up: useShortcutLabel('palette.up'),
    select: useShortcutLabel('palette.select'),
    pin: useShortcutLabel('palette.pinSchema'),
    unpin: useShortcutLabel('palette.unpinSchema'),
  };

  const resultCount = rows.filter(row => row.kind === 'item').length;

  // Backspace no começo do campo também solta o schema (como apagar um chip).
  // O fixar/soltar configurável fica em `usePaletteNavigation`.
  const onInputKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (
      event.key === 'Backspace' &&
      pinnedSchema !== null &&
      event.currentTarget.selectionStart === 0 &&
      event.currentTarget.selectionEnd === 0
    ) {
      event.preventDefault();
      unpinSchema();
    }
  };

  return (
    <div onKeyDown={onKeyDown}>
      <div className="flex h-14 items-center gap-3 border-b border-line-subtle pr-3.5 pl-[18px]">
        <HugeiconsIcon
          icon={Search01Icon}
          className="size-[18px] shrink-0 text-fg-subtle"
        />
        {pinnedSchema !== null && (
          <span
            title="Shift+Tab ou Backspace no campo vazio para soltar"
            className="inline-flex h-6 max-w-[40%] shrink-0 items-center gap-1.5 rounded-[7px] bg-active px-2 text-body text-fg shadow-[inset_0_0_0_1px_var(--line-subtle)]"
          >
            <HugeiconsIcon
              icon={PackageIcon}
              className="size-3.5 shrink-0 text-fg-muted"
            />
            <span className="truncate">{pinnedSchema}</span>
          </span>
        )}
        <input
          ref={inputRef}
          autoFocus
          aria-label={
            pinnedSchema === null
              ? 'Buscar tabela'
              : `Buscar tabela no schema ${pinnedSchema}`
          }
          placeholder={
            pinnedSchema === null
              ? 'Buscar tabela… (ex.: public.users)'
              : 'Buscar tabela no schema…'
          }
          value={query}
          onChange={event => setQuery(event.target.value)}
          onKeyDown={onInputKeyDown}
          className="h-full w-full min-w-0 bg-transparent text-[16px] text-fg outline-hidden placeholder:text-fg-subtle"
        />
        <Kbd>esc</Kbd>
      </div>

      <div
        ref={parentRef}
        className="max-h-96 overflow-x-hidden overflow-y-auto scrollbar-thin px-2 pt-1 pb-2"
      >
        {!hasResults ? (
          <div className="flex flex-col items-center gap-2 py-8 text-center text-body text-fg-subtle">
            {query.trim() && showMascot && mascot !== 'never' && (
              <OctapusAnimated
                scene="scratch"
                className="size-10 text-tinta-text"
              />
            )}
            {pinnedSchema !== null
              ? isSearching
                ? 'Buscando…'
                : query.trim()
                  ? 'Nenhuma tabela com esse nome no schema.'
                  : 'Nenhuma tabela neste schema — ou o banco dele ainda não foi aberto na árvore.'
              : isEmptyCache
                ? 'Nenhuma tabela indexada ainda — abra um banco na árvore.'
                : query.trim()
                  ? 'Nenhum resultado.'
                  : 'Nenhuma tabela acessada recentemente.'}
          </div>
        ) : (
          <div
            role="listbox"
            aria-label="Resultados"
            className="relative w-full"
            style={{ height: `${virtualizer.getTotalSize()}px` }}
          >
            {virtualizer.getVirtualItems().map(virtualRow => {
              const row = rows[virtualRow.index];
              if (!row) return null;

              if (row.kind === 'header') {
                return (
                  <div
                    key={virtualRow.key}
                    className="absolute top-0 left-0 flex w-full items-end px-2.5 pb-1 font-display text-section font-semibold text-fg-subtle"
                    style={{
                      height: `${virtualRow.size}px`,
                      transform: `translateY(${virtualRow.start}px)`,
                    }}
                  >
                    {row.heading}
                  </div>
                );
              }

              const { target, label, indices, subtitle } = row.item;
              const dbType = dbTypeOf(target);
              const isConnecting = connectingId === row.item.key;
              const isActive = virtualRow.index === activeIndex;

              return (
                <div
                  key={virtualRow.key}
                  role="option"
                  aria-selected={isActive}
                  className={cn(
                    'absolute top-0 left-0 flex w-full cursor-default items-center gap-2.5 rounded-md px-2.5 select-none',
                    // Item ativo: active + a pílula de tinta (DESIGN.md, Paleta)
                    isActive &&
                      'bg-active before:absolute before:top-2.5 before:bottom-2.5 before:left-0 before:w-[3px] before:rounded-full before:bg-tinta',
                    isConnecting && 'pointer-events-none opacity-50',
                  )}
                  style={{
                    height: `${virtualRow.size}px`,
                    transform: `translateY(${virtualRow.start}px)`,
                  }}
                  onMouseMove={() => setActiveIndex(virtualRow.index)}
                  onClick={() => !isConnecting && selectItem(row.item)}
                >
                  <span className="flex size-7 shrink-0 items-center justify-center rounded-[7px] bg-hover shadow-[inset_0_0_0_1px_var(--line-subtle)]">
                    <HugeiconsIcon
                      icon={iconOf(target)}
                      className={cn('size-[15px]', DB_TYPE_TEXT_COLOR[dbType])}
                    />
                  </span>

                  <div className="flex min-w-0 flex-1 flex-col">
                    <span className="truncate text-body">
                      <HighlightedLabel text={label} indices={indices} />
                    </span>
                    {/* No item ativo a legenda sobe um degrau: --fg-subtle
                        sobre vidro + realce fica abaixo de 4,5:1. */}
                    <span
                      className={cn(
                        'truncate text-small',
                        isActive ? 'text-fg-muted' : 'text-fg-subtle',
                      )}
                    >
                      {subtitle}
                    </span>
                  </div>

                  {isConnecting ? (
                    <Spinner className="size-3.5 text-fg-subtle" />
                  ) : isActive ? (
                    <span className="inline-flex shrink-0 items-center gap-1.5 text-small text-fg-muted">
                      {actionOf(target)}{' '}
                      {keys.select && <Kbd>{keys.select}</Kbd>}
                    </span>
                  ) : (
                    <Badge>
                      <span
                        aria-hidden
                        className={cn(
                          'size-1.5 rounded-full',
                          DB_TYPE_BG_COLOR[dbType],
                        )}
                      />
                      {DB_TYPE_LABELS[dbType]}
                    </Badge>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>

      <div className="flex h-[38px] items-center gap-4 border-t border-line-subtle px-4 text-small text-fg-subtle">
        <span className="inline-flex items-center gap-1.5">
          {keys.up && <Kbd>{keys.up}</Kbd>}
          {keys.down && <Kbd>{keys.down}</Kbd>}
          navegar
        </span>
        <span className="inline-flex items-center gap-1.5">
          {keys.select && <Kbd>{keys.select}</Kbd>}
          abrir
        </span>
        <span className="inline-flex items-center gap-1.5">
          {pinnedSchema === null ? (
            <>
              {keys.pin && <Kbd>{keys.pin}</Kbd>}
              fixar schema
            </>
          ) : (
            <>
              {keys.unpin && <Kbd>{keys.unpin}</Kbd>}
              soltar schema
            </>
          )}
        </span>
        <span className="inline-flex items-center gap-1.5">
          <Kbd>esc</Kbd>
          fechar
        </span>
        <span className="flex-1" />
        {hasResults && (
          <span className="tabular-nums">
            {resultCount} resultado{resultCount === 1 ? '' : 's'}
          </span>
        )}
      </div>
    </div>
  );
}
