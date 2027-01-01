import type { ReactNode } from 'react';
import { ActionButton, Button, PermissionHandoff, PermissionQueryHandoff } from '../components/ui';
import { ReadState } from '../components/ui/read-state';
import { hasNavPermission, projectPermissions } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { useRbacMe } from '../lib/api/hooks';

export function usePayoutPermissions() {
  const meQ = useRbacMe();
  const permissions = meQ.data?.permissions;
  const grant = (action: string) =>
    meQ.isSuccess && hasNavPermission(permissions, { resource: 'payout', action });
  const { canRead: canReadProjects } = projectPermissions(meQ.isSuccess, permissions);
  return {
    meQ,
    canRead: grant('read'),
    canCreate: grant('create'),
    canUpdate: grant('update'),
    canApprove: grant('approve'),
    canReadProjects,
  };
}

export function PayoutPermissionGate({
  permitted,
  pending,
  permissionError,
  errorTemplate,
  errorMessage,
  deniedMessage,
  rows = 1,
  children,
}: {
  permitted: boolean;
  pending: boolean;
  permissionError: boolean;
  errorTemplate: string;
  errorMessage?: string;
  deniedMessage: string;
  rows?: number;
  children: ReactNode;
}) {
  return (
    <PermissionHandoff
      pending={pending}
      permitted={permitted}
      permissionError={permissionError}
      unavailableMessage={fill(errorTemplate, { message: errorMessage ?? '' })}
      deniedMessage={deniedMessage}
      loadingLabel={text.common.loading}
      rows={rows}
    >
      {children}
    </PermissionHandoff>
  );
}

export function PayoutQueryGate({
  permitted,
  meQ,
  deniedMessage,
  loadFailedText,
  query,
  rows,
  children,
}: {
  permitted: boolean;
  meQ: { isLoading: boolean; isError: boolean; error: { message: string } | null };
  deniedMessage: string;
  loadFailedText: string;
  query: { error: { message: string } | null; isError: boolean; isLoading: boolean };
  rows: number;
  children: ReactNode;
}) {
  return (
    <PermissionQueryHandoff
      permission={{
        pending: meQ.isLoading,
        permitted,
        permissionError: meQ.isError,
        unavailableMessage: fill(loadFailedText, { message: meQ.error?.message ?? '' }),
        deniedMessage,
        loadingLabel: text.common.loading,
        rows,
      }}
      query={query}
      loadFailedText={loadFailedText}
      loadingLabel={text.common.loading}
      rows={rows}
    >
      {children}
    </PermissionQueryHandoff>
  );
}

export function PayoutMutationError({
  isError,
  loadFailedText,
  errorMessage,
}: {
  isError: boolean;
  loadFailedText: string;
  errorMessage?: string;
}) {
  if (!isError) return null;
  return (
    <div className="mt-2">
      <ReadState
        status="error"
        loadingText={text.common.loading}
        loadFailedText={loadFailedText}
        errorMessage={errorMessage}
      />
    </div>
  );
}

export function PayoutPrimarySubmit({
  disabled,
  pending,
  success,
  pendingLabel,
  successLabel,
  label,
}: {
  disabled?: boolean;
  pending: boolean;
  success: boolean;
  pendingLabel: string;
  successLabel: string;
  label: string;
}) {
  return (
    <ActionButton
      type="submit"
      variant="primary"
      disabled={disabled}
      pending={pending}
      success={success}
      pendingLabel={pendingLabel}
      successLabel={successLabel}
    >
      {label}
    </ActionButton>
  );
}

export function PayoutDetailShell({
  title,
  sub,
  backLabel,
  onBack,
  children,
}: {
  title: string;
  sub: string;
  backLabel: string;
  onBack: () => void;
  children: ReactNode;
}) {
  return (
    <ListPage
      title={title}
      sub={sub}
      actions={
        <Button variant="ghost" onClick={onBack}>
          {backLabel}
        </Button>
      }
    >
      {children}
    </ListPage>
  );
}

export function PayoutLifecycleStep({
  title,
  note,
  permitted,
  pending,
  permissionError,
  errorTemplate,
  permissionErrorMessage,
  deniedMessage,
  mutationError,
  mutationErrorMessage,
  children,
}: {
  title: string;
  note?: string;
  permitted: boolean;
  pending: boolean;
  permissionError: boolean;
  errorTemplate: string;
  permissionErrorMessage?: string;
  deniedMessage: string;
  mutationError: boolean;
  mutationErrorMessage?: string;
  children: ReactNode;
}) {
  return (
    <section>
      <h3 className="text-sm font-extrabold">{title}</h3>
      {note ? <p className="mt-1 text-sm text-muted">{note}</p> : null}
      <PayoutPermissionGate
        permitted={permitted}
        pending={pending}
        permissionError={permissionError}
        errorTemplate={errorTemplate}
        errorMessage={permissionErrorMessage}
        deniedMessage={deniedMessage}
      >
        {children}
        <PayoutMutationError
          isError={mutationError}
          loadFailedText={errorTemplate}
          errorMessage={mutationErrorMessage}
        />
      </PayoutPermissionGate>
    </section>
  );
}
