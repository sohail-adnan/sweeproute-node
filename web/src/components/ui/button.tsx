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
          {/* Micro-interaction 10 (button to progress): the button
              turns into its own loader above, then draws a checkmark
              on success — an SVG stroke drawn in by the
              .button-check-draw animation, never a printed tick. */}
          <svg aria-hidden="true" viewBox="0 0 24 24" className="h-4 w-4" fill="none">
            <path
              d="M4 12.5 L9.5 18 L20 6.5"
              className="button-check-draw"
              stroke="currentColor"
              strokeWidth="2.5"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
          {successLabel}
        </>
      ) : (
        children
      )}
    </Button>
  );
}

export interface MutationButtonProps extends ButtonProps {
  mutation: { isPending: boolean; isSuccess: boolean };
  labels: { pending: string; success: string };
}

// The one call a page makes for a write submit (micro-interaction
// 10): the shared ActionButton fed by the caller's mutation state
// and the central text table's pending/success label pair for that
// action. Every wired surface renders through this wrapper, so the
// button-to-progress markup lives in exactly one place.
export function MutationButton({ mutation, labels, children, ...props }: MutationButtonProps) {
  return (
    <ActionButton
      {...props}
      pending={mutation.isPending}
      success={mutation.isSuccess}
      pendingLabel={labels.pending}
      successLabel={labels.success}
    >
      {children}
    </ActionButton>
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
