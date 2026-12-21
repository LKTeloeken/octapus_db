import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  createSavedQuery,
  deleteSavedQuery,
  listSavedQueries,
  updateSavedQuery,
} from '@/api/saved-queries';
import type { SavedQueryInput } from '@/api/types/saved-query.types';
import { queryKeys } from './keys';

export function useSavedQueries(options?: { enabled?: boolean }) {
  return useQuery({
    queryKey: queryKeys.savedQueries,
    queryFn: listSavedQueries,
    enabled: options?.enabled ?? true,
    staleTime: Infinity, // SQLite local — só muda pelas mutações abaixo
  });
}

export function useCreateSavedQuery() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (input: SavedQueryInput) => createSavedQuery(input),
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: queryKeys.savedQueries }),
  });
}

export function useUpdateSavedQuery() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ id, input }: { id: number; input: SavedQueryInput }) =>
      updateSavedQuery(id, input),
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: queryKeys.savedQueries }),
  });
}

export function useDeleteSavedQuery() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (id: number) => deleteSavedQuery(id),
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: queryKeys.savedQueries }),
  });
}
