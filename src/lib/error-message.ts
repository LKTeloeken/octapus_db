import { ApiError, type ApiErrorCode } from '@/api/client';

/**
 * Prefixo que o `Display` do backend põe na frente da mensagem do driver
 * (src-tauri/src/error.rs). Num aviso ele só ocupa espaço: quem lê quer o que
 * o banco disse. Pelo código do erro, nunca adivinhando pelo texto.
 */
const DISPLAY_PREFIX: Partial<Record<ApiErrorCode, string>> = {
  QUERY_ERROR: 'Query error: ',
  CONNECTION_ERROR: 'Connection error: ',
};

/**
 * O texto de uma falha para um aviso (toast): a mensagem do banco como veio,
 * com o `DETAIL` em outra linha, sem o prefixo do backend.
 */
export function errorMessage(error: unknown): string {
  const message = error instanceof Error ? error.message : String(error);
  if (!(error instanceof ApiError)) return message;
  const prefix = DISPLAY_PREFIX[error.code];
  return prefix && message.startsWith(prefix)
    ? message.slice(prefix.length)
    : message;
}
