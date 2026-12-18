import type { Selection } from './review-types';

/**
 * Check a selection sent by the desktop and keep only the fields its scope
 * uses.
 */
export function parseSelection(value: Selection): Selection {
  switch (value.scope) {
    case 'review':
      return { scope: 'review' };
    case 'file':
      if (typeof value.path !== 'string' || !value.path) {
        throw new Error('Select a file first.');
      }
      return { scope: 'file', path: value.path };
    case 'lines': {
      const { path, side, start, end } = value;
      if (
        typeof path !== 'string' ||
        !path ||
        !['additions', 'deletions'].includes(side) ||
        !Number.isInteger(start) ||
        !Number.isInteger(end) ||
        start < 1 ||
        end < start
      ) {
        throw new Error('Select a valid line range first.');
      }
      return { scope: 'lines', path, side, start, end };
    }
    default:
      throw new Error('Unknown review scope.');
  }
}

export function describeSelection(selection: Selection): string {
  switch (selection.scope) {
    case 'review':
      return 'Entire review';
    case 'file':
      return selection.path;
    case 'lines':
      return `${selection.path}:${selection.start}–${selection.end}`;
  }
}
