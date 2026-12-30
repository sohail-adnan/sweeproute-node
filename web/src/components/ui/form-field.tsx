import { forwardRef, type InputHTMLAttributes, type ReactNode, type SelectHTMLAttributes, type TextareaHTMLAttributes } from 'react';
import { cn } from '../../lib/utils';

// The standard form field set (DESIGN rule 3): a labelled field with
// optional help and error lines, and the three controls styled once —
// the retired stylesheet's form rules as components. All wording
// arrives via props from the page (rule 4).
const controlClass =
  'mt-1 block w-full min-w-0 rounded-md border border-line bg-paper px-3 py-3 text-ink';

export interface FormFieldProps {
  label: string;
  help?: string;
  error?: string;
  children: ReactNode;
}

export function FormField({ label, help, error, children }: FormFieldProps) {
  return (
    <label className="my-3 block text-sm font-bold">
      {label}
      {children}
      {help ? <span className="mt-1 block font-normal text-muted">{help}</span> : null}
      {error ? (
        <span className="mt-1 block font-bold text-danger" role="alert">
          {error}
        </span>
      ) : null}
    </label>
  );
}

export const Input = forwardRef<HTMLInputElement, InputHTMLAttributes<HTMLInputElement>>(
  ({ className, ...props }, ref) => <input ref={ref} className={cn(controlClass, className)} {...props} />,
);
Input.displayName = 'Input';

export const Select = forwardRef<HTMLSelectElement, SelectHTMLAttributes<HTMLSelectElement>>(
  ({ className, ...props }, ref) => <select ref={ref} className={cn(controlClass, className)} {...props} />,
);
Select.displayName = 'Select';

export const Textarea = forwardRef<HTMLTextAreaElement, TextareaHTMLAttributes<HTMLTextAreaElement>>(
  ({ className, ...props }, ref) => <textarea ref={ref} className={cn(controlClass, className)} {...props} />,
);
Textarea.displayName = 'Textarea';

export interface FieldSetProps {
  legend: string;
  children: ReactNode;
}

export function FieldSet({ legend, children }: FieldSetProps) {
  return (
    <fieldset className="min-w-0 border-0 p-0">
      <legend className="mb-2 font-extrabold">{legend}</legend>
      {children}
    </fieldset>
  );
}
