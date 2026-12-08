import { cleanup, fireEvent, render, screen } from '@testing-library/preact';
import { SimilarStack } from './SimilarStack';

afterEach(cleanup);

describe('SimilarStack', () => {
  it('says +3 similar and Show fewer', () => {
    const { rerender } = render(<SimilarStack count={3} open={false} label="Photo 3" onToggle={() => {}} />);
    expect(screen.getByTestId('similar-stack').textContent).toBe('+3 similar');
    rerender(<SimilarStack count={3} open={true} label="Photo 3" onToggle={() => {}} />);
    expect(screen.getByTestId('similar-stack').textContent).toBe('Show fewer');
    rerender(<SimilarStack count={1} open={false} label="Photo 3" onToggle={() => {}} />);
    expect(screen.getByTestId('similar-stack').textContent).toBe('+1 similar');
  });

  it('is a button with aria-expanded', () => {
    const onToggle = vi.fn();
    const { rerender } = render(<SimilarStack count={2} open={false} label="Photo 3" onToggle={onToggle} />);
    // The visible text stays short; the name says which photo's burst it opens.
    const button = screen.getByRole('button', { name: 'Show 2 similar photos to Photo 3', expanded: false });
    expect(button.textContent).toBe('+2 similar');
    expect(button.getAttribute('type')).toBe('button');
    fireEvent.click(button);
    expect(onToggle).toHaveBeenCalledTimes(1);
    rerender(<SimilarStack count={2} open={true} label="Photo 3" onToggle={onToggle} />);
    expect(screen.getByRole('button', { name: 'Hide similar photos to Photo 3', expanded: true })).toBe(button);
    expect(button.textContent).toBe('Show fewer');
    rerender(<SimilarStack count={1} open={false} label="Photo 7" onToggle={onToggle} />);
    expect(screen.getByRole('button', { name: 'Show 1 similar photo to Photo 7', expanded: false })).toBe(button);
  });
});
