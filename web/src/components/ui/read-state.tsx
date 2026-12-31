import { fill } from '../../config/text';

// The shared read state for a panel that loads its rows (Gate 6
// extraction for story C6): while a read is in flight the panel
// shows the screen's loading line; when the read is refused it
// shows the refusal with the server's own message inside the
// screen's failure line. Any other status renders nothing — the
// caller renders its rows (or its prompt) itself. The wording
// arrives via props from the central text module (rule 4).
export interface ReadStateProps {
  status: 'loading' | 'error' | 'ready';
  loadingText: string;
  loadFailedText: string;
  errorMessage?: string;
}

export function ReadState({ status, loadingText, loadFailedText, errorMessage }: ReadStateProps) {
  if (status === 'loading') {
    return <p className="text-muted">{loadingText}</p>;
  }
  if (status === 'error') {
    return (
      <p role="alert" className="font-bold text-danger">
        {fill(loadFailedText, { message: errorMessage ?? '' })}
      </p>
    );
  }
  return null;
}
