import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input/input';
import { useSaveQueryDialog } from './use-save-query-dialog';

/** Nome da consulta ao salvar pela primeira vez */
export function SaveQueryDialog({ tabId }: { tabId: string }) {
  const { name, setName, canSave, isSaving, submit, close } =
    useSaveQueryDialog(tabId);

  return (
    <Dialog open onOpenChange={next => !next && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Salvar consulta</DialogTitle>
          <DialogDescription>
            Fica guardada neste computador, para abrir de novo em qualquer banco
            do mesmo tipo.
          </DialogDescription>
        </DialogHeader>

        <form
          onSubmit={event => {
            event.preventDefault();
            void submit();
          }}
        >
          <Input
            label="Nome"
            placeholder="Pedidos de hoje, Clientes inativos…"
            autoFocus
            value={name}
            onChange={event => setName(event.target.value)}
          />
        </form>

        <DialogFooter>
          <Button variant="ghost" size="sm" onClick={close}>
            Cancelar
          </Button>
          <Button size="sm" disabled={!canSave} onClick={() => void submit()}>
            {isSaving ? 'Salvando…' : 'Salvar'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
