import { describe, expect, it } from 'vitest';
import { ApiError } from '@/api/client';
import { RustCommand } from '@/api/commands';
import { errorMessage } from './error-message';

describe('errorMessage', () => {
  it('tira o prefixo do backend e mantém o DETAIL do banco', () => {
    const error = new ApiError(
      'Query error: duplicate key value violates unique constraint "users_pkey"\nDETAIL: Key (id)=(1) already exists.',
      RustCommand.SaveRowChanges,
      'QUERY_ERROR',
    );
    expect(errorMessage(error)).toBe(
      'duplicate key value violates unique constraint "users_pkey"\nDETAIL: Key (id)=(1) already exists.',
    );
  });

  it('só tira o prefixo do próprio código', () => {
    const error = new ApiError(
      'Not found: Query error: x',
      RustCommand.SaveRowChanges,
      'NOT_FOUND',
    );
    expect(errorMessage(error)).toBe('Not found: Query error: x');
  });

  it('erro comum e valor qualquer saem como texto', () => {
    expect(errorMessage(new Error('Query error: boom'))).toBe(
      'Query error: boom',
    );
    expect(errorMessage('falhou')).toBe('falhou');
  });
});
