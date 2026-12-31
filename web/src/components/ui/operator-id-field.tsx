import type { ChangeEvent } from 'react';
import { TextInputField } from './form-field';

// The operator-id field (Gate 6 fix round for story C3): the cloud
// operator-control screens all open by asking which operator they
// act on, through this one field — always named operatorId, always
// required. The label and placeholder wording arrives via props
// from each screen's text section (rule 4).
export interface OperatorIdFieldProps {
  label: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
}

export function OperatorIdField({ label, placeholder, value, onChange }: OperatorIdFieldProps) {
  const handleChange = (event: ChangeEvent<HTMLInputElement>) => onChange(event.target.value);
  return (
    <TextInputField
      label={label}
      name="operatorId"
      required
      placeholder={placeholder}
      value={value}
      onChange={handleChange}
    />
  );
}
