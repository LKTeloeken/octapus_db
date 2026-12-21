import type {
  EditableInfo,
  QueryColumnInfo,
  RowEdit,
  RowInsert,
} from '@/api/types/query.types';
import type { SortSpec } from '@/api/types/browse.types';
import type { CopiedCell, CopiedRows } from '@/stores/grid-clipboard-store';

export type DataTableRow = (string | null)[];

/** Horizontal grid (default) vs transposed record view (fields as rows) */
export type ResultsViewMode = 'table' | 'vertical';

/** Pending row changes flushed together when the user saves */
export interface SaveRowChanges {
  edits: RowEdit[];
  inserts: RowInsert[];
  /** PK tuples (EditableInfo.primaryKeyColumns order) of rows to delete */
  deletes: (string | null)[][];
}

// O estado das pendências mora na store (por aba); os tipos vêm de lá.
export type {
  AddedRow,
  CellChange,
  ChangesMap,
} from '@/stores/pending-changes-store';

/** How a click on a row handle mutates the current selection */
export type RowSelectionMode = 'single' | 'toggle' | 'range';

/** Endereço de uma célula na grade */
export interface CellPosition {
  rowIndex: number;
  columnName: string;
}

/** The single cell currently open for editing/viewing, or null */
export type ActiveCell = CellPosition | null;
/** Célula sob o cursor do teclado (navegação), independente da que está aberta */
export type FocusedCell = CellPosition | null;
export type ActivateCellFn = (rowIndex: number, columnName: string) => void;
export type FocusCellFn = (rowIndex: number, columnName: string) => void;

export interface ResultsTableProps {
  columns: QueryColumnInfo[];
  rows: DataTableRow[];
  /**
   * Ordena por uma coluna (clique no ícone do cabeçalho; alterna asc↔desc).
   * Sem ele a grade não ordena e o ícone nem aparece (resultado de query).
   */
  onSort?: (column: string) => void;
  onLoadMore: () => void;
  /** Resolve to persist; reject to keep the pending (highlighted) changes */
  onSave: (changes: SaveRowChanges) => void | Promise<void>;
  /** Busca o resultado inteiro no banco; sem ela a exportação leva só o carregado */
  onFetchAllRows?: () => Promise<DataTableRow[]>;
  /** Nome base do arquivo gerado na exportação, sem extensão */
  exportFileName?: string;
  /**
   * Colunas cujo valor o banco gera — serial, identity, `now()`… (ver
   * `useColumnDefaults`): duplicar as deixa como DEFAULT e a exportação SQL
   * pode omiti-las
   */
  defaultColumns?: ReadonlySet<string>;
  /** The column/direction currently ordering the data (incl. the PK default) */
  activeSort?: SortSpec | null;
  editableInfo?: EditableInfo | null;
  /** Nomes de colunas ocultas no front (só renderização; índices e edição
   *  continuam usando o array `columns` completo) */
  hiddenColumns?: Set<string>;
  isLoading?: boolean;
  isLoadingMore?: boolean;
  hasMore?: boolean;
  executionTimeMs?: number;
  totalCount?: number | null;
  rowCount?: number;
  /** Message shown when there are no rows */
  emptyMessage?: string;
  /** Painel lateral com o valor da célula sob o cursor (a aba de tabela liga) */
  showValuePanel?: boolean;
  /** Botão de fechar do painel; sem ele o painel não mostra o X */
  onCloseValuePanel?: () => void;
  /** Id da aba dona da grade: a busca (Cmd/Ctrl+F) guarda o estado por ele */
  searchScopeId: string;
  /**
   * Várias grades na tela (assistente): a grade vira uma região de teclado e
   * só atende atalhos com o foco dentro dela (`keyboard-scope.ts`)
   */
  keyboardScope?: boolean;
  className?: string;
}

// useResultsTable function types
export type IsPrimaryKeyColumnFn = (columnName: string) => boolean;
export type IsColumnEditableFn = (columnName: string) => boolean;
export type UpdateCellFn = (
  rowIndex: number,
  columnId: string,
  originalValue: string | null,
  newValue: string | null,
) => void;
export type IsRowFlagFn = (rowIndex: number) => boolean;

/** Linha pendente, para os marcadores da scrollbar */
export interface PendingMarker {
  row: number;
  kind: 'edited' | 'added' | 'removed';
}
export type IsRowModifiedFn = IsRowFlagFn;
export type IsCellModifiedFn = (rowIndex: number, columnId: string) => boolean;
export type GetCellDisplayValueFn = (
  rowIndex: number,
  columnId: string,
  originalValue: string | null,
) => string | null;
export type DiscardChangesFn = () => void;
export type SaveFn = () => void;
export type AddRowFn = () => void;
export type RemoveSelectedFn = () => void;
export type ClearSelectionFn = () => void;
export type ToggleRowSelectionFn = (
  rowIndex: number,
  mode: RowSelectionMode,
) => void;
/**
 * Clique no cabeçalho da coluna: seleciona todos os valores dela. Com
 * `additive` (Shift/Cmd), soma (ou tira) a coluna da seleção atual.
 */
export type ToggleColumnSelectionFn = (
  columnName: string,
  additive?: boolean,
) => void;
/** O que foi selecionado por último — decide o que o Cmd/Ctrl+C copia */
export type LastSelection = 'rows' | 'cells' | 'columns';
export type SelectAllRowsFn = () => void;

export interface UseResultsTableParams {
  rows: DataTableRow[];
  columns: QueryColumnInfo[];
  editableInfo: EditableInfo | null | undefined;
}

export interface UseResultsTableReturn {
  pendingMarkers: PendingMarker[];
  isEditable: boolean;
  isPrimaryKeyColumn: IsPrimaryKeyColumnFn;
  isColumnEditable: IsColumnEditableFn;
  /** Existing rows + pending added rows, ready for the virtualizer */
  displayRows: DataTableRow[];
  updateCell: UpdateCellFn;
  isRowModified: IsRowModifiedFn;
  isCellModified: IsCellModifiedFn;
  /** Célula de linha nova não tocada (índice da coluna em `columns`) */
  isCellDefault: (rowIndex: number, columnIndex: number) => boolean;
  isRowAdded: IsRowFlagFn;
  isRowRemoved: IsRowFlagFn;
  isRowSelected: IsRowFlagFn;
  isColumnSelected: (columnName: string) => boolean;
  /** Linhas existentes selecionadas, na ordem da grade (sem as adicionadas) */
  selectedRows: DataTableRow[];
  getCellDisplayValue: GetCellDisplayValueFn;
  /** The single cell open for editing/viewing, or null */
  activeCell: ActiveCell;
  activateCell: ActivateCellFn;
  deactivateCell: () => void;
  /** Célula sob o cursor do teclado (moldura), ou null */
  focusedCell: FocusedCell;
  focusCell: FocusCellFn;
  setFocusedCell: (cell: FocusedCell) => void;
  /** Origem do bloco de células (o outro canto é o cursor), ou null */
  cellAnchor: CellPosition | null;
  /** Move o cursor mantendo a origem: Shift+clique/setas e arraste */
  extendCellSelection: FocusCellFn;
  /** O que foi selecionado por último — decide o que o Cmd/Ctrl+C copia */
  getLastSelection: () => LastSelection;
  /** Colunas selecionadas pelo cabeçalho (qualquer ordem) */
  selectedColumns: ReadonlySet<string>;
  /** Índices na grade das linhas selecionadas (inclui as novas), em ordem */
  selectedRowIndices: () => number[];
  /** Valores da linha em todas as colunas, com as edições pendentes */
  rowCells: (rowIndex: number) => CopiedCell[];
  /** Duplica as linhas selecionadas (ou a do cursor); devolve quantas */
  duplicateRows: () => number;
  /** Cola linhas copiadas como novas; devolve quantas entraram */
  pasteRows: (copied: CopiedRows) => number;
  toggleRowSelection: ToggleRowSelectionFn;
  /** Seleciona todas as linhas da grade (carregadas + adicionadas) */
  selectAllRows: SelectAllRowsFn;
  /** Clique no "#" do header: seleciona tudo, ou limpa se já estava tudo */
  toggleAllRowsSelection: SelectAllRowsFn;
  /** true quando toda linha selecionável da grade está selecionada */
  allRowsSelected: boolean;
  toggleColumnSelection: ToggleColumnSelectionFn;
  clearSelection: ClearSelectionFn;
  addRow: AddRowFn;
  removeSelected: RemoveSelectedFn;
  discardChanges: DiscardChangesFn;
  save: SaveFn;
  /** Gravando as pendências no banco */
  isSaving: boolean;
  changesCount: number;
  addedCount: number;
  removedCount: number;
  pendingCount: number;
}
