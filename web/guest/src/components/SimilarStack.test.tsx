import { cleanup, fireEvent, render, screen } from '@testing-library/preact';
import { SimilarStack } from './SimilarStack';

afterEach(cleanup);

describe('SimilarStack', () => {
  it('says +3 similar and Show fewer', () => {
    const { rerender } = render(<SimilarStack count={3} open={false} onToggle={() => {}} />);
    expect(screen.getByTestId('similar-stack').textContent).toBe('+3 similar');
    rerender(<SimilarStack count={3} open={true} onToggle={() => {}} />);
    expect(screen.getByTestId('similar-stack').textContent).toBe('Show fewer');
    rerender(<SimilarStack count={1} open={false} onToggle={() => {}} />);
    expect(screen.getByTestId('similar-stack').textContent).toBe('+1 similar');
  });

  it('is a button with aria-expanded', () => {
    const onToggle = vi.fn();
    const { rerender } = render(<SimilarStack count={2} open={false} onToggle={onToggle} />);
    const button = screen.getByRole('button', { name: '+2 similar', expanded: false });
    expect(button.getAttribute('type')).toBe('button');
    fireEvent.click(button);
    expect(onToggle).toHaveBeenCalledTimes(1);
    rerender(<SimilarStack count={2} open={true} onToggle={onToggle} />);
    expect(screen.getByRole('button', { name: 'Show fewer', expanded: true })).toBe(button);
  });
});
