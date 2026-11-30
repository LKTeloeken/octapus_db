import { cn } from '@/lib/utils';

/** Posição de cada ventosa no arco (margem de baixo, em % do tamanho) e atraso */
const SUCKERS = [
  { lift: '0%', delay: '0ms' },
  { lift: '22%', delay: '120ms' },
  { lift: '30%', delay: '240ms' },
  { lift: '22%', delay: '360ms' },
  { lift: '0%', delay: '480ms' },
] as const;

/**
 * Carregando em linha (DESIGN.md, Carregando): cinco ventosas num arco que
 * acendem em sequência, no lugar do spinner que gira. A cor vem do `text-*`
 * (`currentColor`) e o tamanho do `size-*`, como um ícone.
 */
function Spinner({ className, ...props }: React.ComponentProps<'span'>) {
  return (
    <span
      role="status"
      aria-label="Carregando"
      className={cn('inline-flex size-4 shrink-0', className)}
      {...props}
    >
      {/*
        O arco fica num invólucro: `%` de padding e margem contam sobre a
        largura do bloco que contém o elemento. Direto no span de fora, esse
        bloco era o pai do spinner — numa linha larga (barra de status, aba)
        o padding passava de 100 px e as ventosas saíam da caixa.
      */}
      <span className="flex size-full items-end justify-center gap-[6%] pb-[18%]">
        {SUCKERS.map(({ lift, delay }) => (
          <span
            key={delay}
            className="aspect-square w-[15%] animate-suck rounded-full bg-current motion-reduce:animate-pulse"
            style={{ marginBottom: lift, animationDelay: delay }}
          />
        ))}
      </span>
    </span>
  );
}

export { Spinner };
