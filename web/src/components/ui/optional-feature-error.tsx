import { ApiError } from '../../lib/api/client';
import { fill, text } from '../../config/text';

export function OptionalFeatureError({ error }: { error: Error }) {
  const message =
    error instanceof ApiError && error.status === 404
      ? text.money.loadError.switchedOff
      : fill(text.money.loadError.failed, { message: error.message });
  return (
    <p role="alert" className="font-bold text-danger">
      {message}
    </p>
  );
}
