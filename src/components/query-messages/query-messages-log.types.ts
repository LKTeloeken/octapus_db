import type { QueryLogEntry } from '@/stores/query-results-store';

export type { QueryLogEntry };

export interface QueryMessagesLogProps {
  className?: string;
  entries: QueryLogEntry[];
  onClear: () => void;
  /** Cancela a execução em andamento; sem ele (banco sem cancelamento) só espera */
  onCancel?: () => void;
  isCancelling?: boolean;
}
