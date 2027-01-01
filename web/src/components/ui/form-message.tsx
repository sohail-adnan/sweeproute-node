import { useState } from 'react';

// The standard form outcome line (Gate 6 fix round for story C3): a
// submitted form answers in one place — a plain status line on
// success, a bold danger alert on failure, and nothing before the
// first answer. The pages that repeated this paragraph shape now
// share it here, together with the message state that drives it.
// Wording arrives via props and the hook's setters (rule 4); this
// file carries no product strings of its own.
export interface FormMessageProps {
  msg: string;
  failed: boolean;
}

export function FormMessage({ msg, failed }: FormMessageProps) {
  if (!msg) return null;
  return (
    <p role={failed ? 'alert' : 'status'} className={failed ? 'mt-3 font-bold text-danger' : 'mt-3'}>
      {msg}
    </p>
  );
}

/** The message state behind FormMessage: the current line, whether
 *  it is a failure, and the reset / succeed / fail transitions every
 *  form here performs around its mutation. */
export function useFormMessage() {
  const [msg, setMsg] = useState('');
  const [failed, setFailed] = useState(false);
  const reset = () => {
    setMsg('');
    setFailed(false);
  };
  const succeed = (message: string) => {
    setFailed(false);
    setMsg(message);
  };
  const fail = (message: string) => {
    setFailed(true);
    setMsg(message);
  };
  return { msg, failed, reset, succeed, fail };
}

/** The mutation callbacks behind a form's message line: on success
 *  the line is the given success wording (a fixed string, or built
 *  from the server's answer), on failure it is the server's own
 *  message. The forms that repeated this pair around their mutation
 *  (the Cloud veto, the wallet connection save, …) share it here. */
export function mutationMessageCallbacks<Result>(
  setMsg: (message: string) => void,
  success: string | ((result: Result) => string),
) {
  return {
    onSuccess: (result: Result) => setMsg(typeof success === 'function' ? success(result) : success),
    onError: (err: Error) => setMsg(err.message),
  };
}
