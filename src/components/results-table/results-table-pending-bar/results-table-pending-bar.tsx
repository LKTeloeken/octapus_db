import { HugeiconsIcon } from '@hugeicons/react';
import { Undo02Icon } from '@hugeicons/core-free-icons';
import { memo } from 'react';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Kbd } from '@/components/ui/kbd';
import { Spinner } from '@/components/ui/spinner';
import { useShortcutLabel } from '@/lib/keybindings/use-shortcuts';
import type { ResultsTablePendingBarProps } from './results-table-pending-bar.types';

const Dot = ({ className }: { className: string }) => (
  <span aria-hidden className={`size-1.5 rounded-full ${className}`} />
);

/**
 * Barra flutuante de alterações pendentes (DESIGN.md §8): vidro sobre a grade,
 * centralizada acima da status bar. Sobe 12 px ao aparecer; só existe enquanto
 * há algo a salvar.
 */
export const ResultsTablePendingBar = memo(
  ({
    changesCount,
    addedCount,
    removedCount,
    isSaving = false,
    onDiscard,
    onSave,
  }: ResultsTablePendingBarProps) => {
    const total = changesCount + addedCount + removedCount;
    const saveKey = useShortcutLabel('grid.save');

    return (
      <div
        role="status"
        aria-busy={isSaving}
        className="glass pointer-events-auto flex h-11 items-center gap-2.5 rounded-lg pr-1.5 pl-3.5 animate-in fade-in-0 slide-in-from-bottom-3 duration-240 ease-out"
      >
        <span className="text-body font-medium whitespace-nowrap text-fg">
          {total} alteraç{total === 1 ? 'ão' : 'ões'}
        </span>
        {changesCount > 0 && (
          <Badge variant="warning">
            <Dot className="bg-warning" />
            {changesCount} editada{changesCount === 1 ? '' : 's'}
          </Badge>
        )}
        {addedCount > 0 && (
          <Badge variant="success">
            <Dot className="bg-success" />
            {addedCount} nova{addedCount === 1 ? '' : 's'}
          </Badge>
        )}
        {removedCount > 0 && (
          <Badge variant="danger">
            <Dot className="bg-danger" />
            {removedCount} removida{removedCount === 1 ? '' : 's'}
          </Badge>
        )}
        <span aria-hidden className="mx-0.5 h-4 w-px bg-line" />
        <Button
          variant="ghost"
          size="sm"
          disabled={isSaving}
          onClick={onDiscard}
        >
          <HugeiconsIcon icon={Undo02Icon} />
          Descartar
        </Button>
        <Button size="sm" disabled={isSaving} onClick={onSave}>
          {isSaving ? (
            <>
              <Spinner className="size-3.5" />
              Salvando…
            </>
          ) : (
            <>
              Salvar
              {saveKey && <Kbd variant="inverse">{saveKey}</Kbd>}
            </>
          )}
        </Button>
      </div>
    );
  },
);

ResultsTablePendingBar.displayName = 'ResultsTablePendingBar';
