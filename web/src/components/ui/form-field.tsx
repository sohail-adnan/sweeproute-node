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

export interface TextInputFieldProps extends InputHTMLAttributes<HTMLInputElement> {
  label: string;
}

/** One labelled text input (Gate 6 fix round for story C3): the
 *  FormField + Input pairing the form screens repeat most, composed
 *  once here. Every control prop (name, required, placeholder,
 *  value, onChange, min, max, type…) passes through to the Input. */
export function TextInputField({ label, ...props }: TextInputFieldProps) {
  return (
    <FormField label={label}>
      <Input {...props} />
    </FormField>
  );
}

export interface SelectFieldOption {
  value: string;
  label: string;
  key?: string;
}

export interface SelectFieldProps extends SelectHTMLAttributes<HTMLSelectElement> {
  label: string;
  options: readonly SelectFieldOption[];
}

/** One labelled select over a value/label option list (Gate 6 fix
 *  round for story N5): the FormField + Select + option-map pairing
 *  the picker screens repeat, composed once here alongside
 *  TextInputField. Every other select prop (value, onChange,
 *  aria-label…) passes through to the Select. An option's key
 *  defaults to its value. */
export function SelectField({ label, options, ...props }: SelectFieldProps) {
  return (
    <FormField label={label}>
      <Select {...props}>
        {options.map((option) => (
          <option key={option.key ?? option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </Select>
    </FormField>
  );
}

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
