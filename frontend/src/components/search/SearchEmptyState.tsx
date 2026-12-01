import React from 'react';
import { EmptyState, Button } from '@/components/ui';
import { SearchX } from 'lucide-react';
import { useApp } from '@/context';

export interface SearchEmptyStateProps {
  query?: string;
  onReset?: () => void;
}

export const SearchEmptyState: React.FC<SearchEmptyStateProps> = ({ query, onReset }) => {
  const { searchQuery, setSearchQuery, setSearchFilter } = useApp();
  const activeQuery = query !== undefined ? query : searchQuery;

  const handleReset = () => {
    if (onReset) {
      onReset();
    } else {
      setSearchQuery('');
      setSearchFilter('all');
    }
  };

  return (
    <EmptyState
      icon={<SearchX className="h-5 w-5" />}
      title="No matching items found."
      description={
        activeQuery
          ? `No entries matched "${activeQuery}". Try searching for words, code symbols, or screenshot text.`
          : 'No entries match the selected filter criteria.'
      }
      action={
        <Button variant="secondary" size="sm" onClick={handleReset}>
          Clear Search & Filters
        </Button>
      }
    />
  );
};

