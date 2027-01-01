import * as Dialog from '@radix-ui/react-dialog';
import { useEffect, useState, type FormEvent } from 'react';
import { Badge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { ErrorNote } from '../components/ui/error-note';
import { FormField, Input } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import {
  useRevealSecret,
  useSecretMetadata,
  useSecrets,
  useUpdateSecret,
} from '../lib/api/hooks';
import type { SecretEntrySummary } from '../lib/api/types';

const PAGE_LIMIT = 25;
const REVEAL_TIMEOUT_SECONDS = 30;

interface RevealedEntry {
  name: string;
  value: string;
  secondsLeft: number;
}

function formatUnix(unix?: number | null): string {
  if (!unix) return text.admin.secrets.unknownDate;
  return new Date(unix * 1000).toLocaleDateString();
}

// Secret manager (story U2): lists secret entries by name and path,
// masked by default. Revealing a value requires operator_admin
// permission (Casbin) and a fresh 6-digit TOTP step-up code, shows
// the value once in place, and re-masks on navigation or timeout.
// Updating writes a new value through the secret manager without ever
// displaying the old value.
import { LoadingSkeleton } from '../components/ui/skeleton';
export function SecretsPage() {
  const page = pageById('secret-manager');
  const t = text.admin.secrets;

  const [query, setQuery] = useState('');
  const [offset, setOffset] = useState(0);
  const secretsQ = useSecrets(PAGE_LIMIT, offset, query);
  const revealMutation = useRevealSecret();
  const updateMutation = useUpdateSecret();

  const [revealed, setRevealed] = useState<RevealedEntry | null>(null);
  const [revealTarget, setRevealTarget] = useState<SecretEntrySummary | null>(null);
  const [totpCode, setTotpCode] = useState('');
  const [revealError, setRevealError] = useState('');

  const [updateTarget, setUpdateTarget] = useState<SecretEntrySummary | null>(null);
  const metadataQ = useSecretMetadata(revealTarget?.name ?? updateTarget?.name);
  const [isAdding, setIsAdding] = useState(false);
  const [newName, setNewName] = useState('');
  const [newValue, setNewValue] = useState('');
  const [updateError, setUpdateError] = useState('');
  const [updatedNotice, setUpdatedNotice] = useState<Record<string, string>>({});

  // Auto-re-mask timer and immediate clear on unmount / navigation.
  useEffect(() => {
    if (!revealed) return undefined;
    if (revealed.secondsLeft <= 0) {
      setRevealed(null);
      return undefined;
    }
    const timer = window.setTimeout(() => {
      setRevealed((prev) =>
        prev && prev.name === revealed.name
          ? { ...prev, secondsLeft: prev.secondsLeft - 1 }
          : prev,
      );
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [revealed]);

  useEffect(() => {
    return () => {
      setRevealed(null);
    };
  }, []);

  const openRevealDialog = (entry: SecretEntrySummary) => {
    setRevealTarget(entry);
    setTotpCode('');
    setRevealError('');
  };

  const openUpdateDialog = (entry: SecretEntrySummary | null) => {
    setUpdateTarget(entry);
    setIsAdding(entry === null);
    setNewName(entry?.name ?? '');
    setNewValue('');
    setUpdateError('');
  };

  const closeUpdateDialog = (open: boolean) => {
    if (!open) {
      setUpdateTarget(null);
      setIsAdding(false);
      setNewName('');
      setNewValue('');
      setUpdateError('');
    }
  };

  const onConfirmReveal = (event: FormEvent) => {
    event.preventDefault();
    if (!revealTarget) return;
    setRevealError('');
    revealMutation.mutate(
      { name: revealTarget.name, totpCode: totpCode.trim() },
      {
        onSuccess: (res) => {
          setRevealed({
            name: res.name,
            value: res.value,
            secondsLeft: REVEAL_TIMEOUT_SECONDS,
          });
          setRevealTarget(null);
          setTotpCode('');
        },
        onError: (err) => {
          setRevealError(err.message);
        },
      },
    );
  };

  const onConfirmUpdate = (event: FormEvent) => {
    event.preventDefault();
    const targetName = (updateTarget?.name ?? newName).trim();
    if (!targetName || !newValue) return;
    setUpdateError('');
    updateMutation.mutate(
      { name: targetName, value: newValue },
      {
        onSuccess: () => {
          if (revealed?.name === targetName) {
            setRevealed(null);
          }
          setUpdatedNotice((prev) => ({ ...prev, [targetName]: t.updatedNotice }));
          closeUpdateDialog(false);
        },
        onError: (err) => {
          setUpdateError(err.message);
        },
      },
    );
  };

  if (secretsQ.isLoading) {
    return (
      <ListPage title={page.title} sub={page.sub}>
        <LoadingSkeleton label={text.common.loading} rows={3} />
      </ListPage>
    );
  }

  if (secretsQ.isError) {
    return (
      <ListPage title={page.title} sub={page.sub}>
        <ErrorNote
          title={text.common.errorTitle}
          body={secretsQ.error instanceof Error ? secretsQ.error.message : text.common.errorBody}
          retryLabel={text.common.retry}
          onRetry={() => {
            void secretsQ.refetch();
          }}
        />
      </ListPage>
    );
  }

  const data = secretsQ.data;
  const entries = data?.secrets ?? [];
  const total = data?.total ?? 0;
  const badEntries = data?.badEntries ?? [];
  const start = total === 0 ? 0 : offset + 1;
  const end = Math.min(offset + entries.length, total);

  return (
    <ListPage
      title={page.title}
      sub={page.sub}
      actions={
        <Button variant="primary" size="sm" onClick={() => openUpdateDialog(null)}>
          {t.addSecret}
        </Button>
      }
    >
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <div className="mb-4 max-w-sm">
          <FormField label={t.searchLabel}>
            <Input
              id="secrets-search"
              type="search"
              value={query}
              placeholder={t.searchPlaceholder}
              onChange={(e) => {
                setQuery(e.target.value);
                setOffset(0);
              }}
            />
          </FormField>
        </div>

        {entries.length === 0 ? (
          <EmptyState message={query.trim() ? t.emptyFiltered : t.empty} />
        ) : (
          <div>
            {entries.map((entry) => {
              const isRevealed = revealed?.name === entry.name;
              const notice = updatedNotice[entry.name];
              return (
                <div
                  key={entry.name}
                  className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0"
                >
                  <div className="min-w-0 flex-1">
                    <div className="font-bold wrap-anywhere">{entry.name}</div>
                    <div className="text-sm text-muted wrap-anywhere">
                      {entry.path} · {t.createdLabel}: {formatUnix(entry.createdUnix)}
                      {entry.expiresUnix ? ` · ${t.expiresLabel}: ${formatUnix(entry.expiresUnix)}` : ''}
                    </div>
                    <div className="mt-2 flex flex-wrap gap-2">
                      {isRevealed ? (
                        <Button variant="ghost" size="sm" onClick={() => setRevealed(null)}>
                          {t.hide}
                        </Button>
                      ) : (
                        <Button variant="ghost" size="sm" onClick={() => openRevealDialog(entry)}>
                          {t.reveal}
                        </Button>
                      )}
                      <Button variant="ghost" size="sm" onClick={() => openUpdateDialog(entry)}>
                        {t.update}
                      </Button>
                    </div>
                    <div role="status">
                      {isRevealed && revealed ? (
                        <div className="mt-2 rounded-control border border-line bg-paper p-3">
                          <p className="text-sm font-bold">
                            {fill(t.revealedTitle, { seconds: revealed.secondsLeft })}
                          </p>
                          <p className="mt-1 wrap-anywhere" data-testid={`revealed-value-${entry.name}`}>
                            {revealed.value}
                          </p>
                        </div>
                      ) : notice ? (
                        <p className="mt-2 text-sm text-muted">{notice}</p>
                      ) : null}
                    </div>
                  </div>
                  <div className="flex-none">
                    <Badge tone={isRevealed ? 'ok' : 'neutral'}>
                      {isRevealed ? t.reveal : t.maskedLabel}
                    </Badge>
                  </div>
                </div>
              );
            })}
          </div>
        )}

        {total > PAGE_LIMIT ? (
          <div className="mt-4 flex flex-wrap items-center justify-between gap-2 border-t border-line pt-3">
            <span className="text-sm text-muted">
              {fill(t.paginationInfo, { start, end, total })}
            </span>
            <div className="flex gap-2">
              <Button
                variant="ghost"
                size="sm"
                disabled={offset === 0}
                onClick={() => setOffset(Math.max(0, offset - PAGE_LIMIT))}
              >
                {t.prevPage}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                disabled={offset + PAGE_LIMIT >= total}
                onClick={() => setOffset(offset + PAGE_LIMIT)}
              >
                {t.nextPage}
              </Button>
            </div>
          </div>
        ) : null}
      </Panel>

      {badEntries.length > 0 ? (
        <Panel title={t.badEntriesTitle} sub={t.badEntriesBody}>
          <ul className="list-disc pl-5 text-sm text-muted">
            {badEntries.map((name) => (
              <li key={name} className="wrap-anywhere">
                {name}
              </li>
            ))}
          </ul>
        </Panel>
      ) : null}

      <Dialog.Root
        open={Boolean(revealTarget)}
        onOpenChange={(open) => {
          if (!open) {
            setRevealTarget(null);
            setTotpCode('');
            setRevealError('');
          }
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 bg-ink opacity-40" />
          <Dialog.Content className="fixed inset-x-4 top-1/2 mx-auto w-full max-w-sm -translate-y-1/2 rounded-panel border border-line bg-panel p-5 shadow-panel">
            <Dialog.Title>
              {fill(t.revealDialogTitle, { name: revealTarget?.name ?? '' })}
            </Dialog.Title>
            <Dialog.Description className="mt-2 text-muted">
              {t.revealDialogBody}
            </Dialog.Description>
            {metadataQ.data ? (
              <p className="mt-2 text-sm text-muted wrap-anywhere">
                {metadataQ.data.path} · {t.createdLabel}: {formatUnix(metadataQ.data.createdUnix)}
              </p>
            ) : null}
            <form onSubmit={onConfirmReveal} className="mt-4 space-y-3">
              <FormField label={t.totpCodeLabel} error={revealError || undefined}>
                <Input
                  id="reveal-totp-code"
                  type="text"
                  inputMode="numeric"
                  autoComplete="one-time-code"
                  value={totpCode}
                  placeholder={t.totpCodePlaceholder}
                  onChange={(e) => setTotpCode(e.target.value)}
                  required
                />
              </FormField>
              <div className="flex flex-wrap justify-end gap-2">
                <Dialog.Close asChild>
                  <Button type="button" variant="ghost">
                    {t.cancel}
                  </Button>
                </Dialog.Close>
                <Button type="submit" variant="primary" disabled={revealMutation.isPending}>
                  {revealMutation.isPending ? t.revealing : t.revealConfirm}
                </Button>
              </div>
            </form>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root open={Boolean(updateTarget) || isAdding} onOpenChange={closeUpdateDialog}>
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 bg-ink opacity-40" />
          <Dialog.Content className="fixed inset-x-4 top-1/2 mx-auto w-full max-w-sm -translate-y-1/2 rounded-panel border border-line bg-panel p-5 shadow-panel">
            <Dialog.Title>
              {updateTarget
                ? fill(t.updateDialogTitle, { name: updateTarget.name })
                : t.addDialogTitle}
            </Dialog.Title>
            <Dialog.Description className="mt-2 text-muted">
              {updateTarget ? t.updateDialogBody : t.addDialogBody}
            </Dialog.Description>
            <form onSubmit={onConfirmUpdate} className="mt-4 space-y-3">
              {!updateTarget ? (
                <FormField label={t.secretNameLabel}>
                  <Input
                    id="secret-entry-name"
                    type="text"
                    value={newName}
                    placeholder={t.secretNamePlaceholder}
                    onChange={(e) => setNewName(e.target.value)}
                    required
                  />
                </FormField>
              ) : null}
              <FormField label={t.newValueLabel} error={updateError || undefined}>
                <Input
                  id="secret-new-value"
                  type="password"
                  autoComplete="new-password"
                  value={newValue}
                  placeholder={t.newValuePlaceholder}
                  onChange={(e) => setNewValue(e.target.value)}
                  required
                />
              </FormField>
              <div className="flex flex-wrap justify-end gap-2">
                <Dialog.Close asChild>
                  <Button type="button" variant="ghost">
                    {t.cancel}
                  </Button>
                </Dialog.Close>
                <Button type="submit" variant="primary" disabled={updateMutation.isPending}>
                  {updateMutation.isPending ? t.updating : t.updateConfirm}
                </Button>
              </div>
            </form>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </ListPage>
  );
}
