import { Slot } from '@radix-ui/react-slot';
import { cva, type VariantProps } from 'class-variance-authority';
import { forwardRef, type ButtonHTMLAttributes } from 'react';
import { cn } from '../../lib/utils';

// The standard button (DESIGN rule 3). Variants mirror the retired
// stylesheet's .btn family; every colour and measure resolves to a
// token (rule 1). Wording always arrives as children from the page —
// this part carries no product strings (rule 4).
const buttonVariants = cva(
  'inline-flex cursor-pointer items-center justify-center gap-2 rounded-md border font-extrabold no-underline disabled:cursor-not-allowed disabled:opacity-55',
  {
    variants: {
      variant: {
        primary: 'border-accent bg-accent text-on-accent hover:border-accent-strong hover:bg-accent-strong',
        outline: 'border-line bg-panel text-ink',
        ghost: 'border-line bg-transparent text-ink',
        danger: 'border-2 border-danger bg-transparent text-danger',
      },
      size: {
        default: 'min-h-10 px-4 py-2 text-sm',
        sm: 'min-h-9 px-3 py-1 text-sm',
      },
    },
    defaultVariants: { variant: 'outline', size: 'default' },
  },
);

export interface ButtonProps
  extends ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof buttonVariants> {
  asChild?: boolean;
}

export interface ActionButtonProps extends ButtonProps {
  pending: boolean;
  success?: boolean;
  pendingLabel: string;
  successLabel: string;
}

export function ActionButton({
  pending,
  success = false,
  pendingLabel,
  successLabel,
  children,
  disabled,
  ...props
}: ActionButtonProps) {
  return (
    <Button {...props} disabled={disabled || pending} aria-live="polite">
      {pending ? (
        <>
          <span aria-hidden="true" className="h-4 w-4 animate-spin rounded-full border-2 border-current border-r-transparent" />
          {pendingLabel}
        </>
      ) : success ? (
        <>
          <span aria-hidden="true">✓</span>
          {successLabel}
        </>
      ) : (
        children
      )}
    </Button>
  );
}

const Button = forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, asChild = false, type = 'button', ...props }, ref) => {
    const Comp = asChild ? Slot : 'button';
    return (
      <Comp ref={ref} type={asChild ? undefined : type} className={cn(buttonVariants({ variant, size }), className)} {...props} />
    );
  },
);
Button.displayName = 'Button';

export { Button, buttonVariants };
