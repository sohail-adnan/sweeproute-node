import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { SplitRail } from '../components/ui/amount-display';
import { Badge, statusTone } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { chainName } from '../config/chains';
import { fill, text } from '../config/text';
import { ApiError } from '../lib/api/client';
import {
  useChooseUnifiedRail,
  useCreateCardSession,
  useCreateWhopSession,
  usePublicCheckout,
  useUnifiedCheckout,
} from '../lib/api/hooks';
import type {
  CardOnrampSessionResponse,
  ChooseUnifiedRailResponse,
  Payment,
  UnifiedCheckout,
  WhopSessionResponse,
} from '../lib/api/types';
import {
  getCountdownState,
  isPaymentPaid,
  isPaymentPayable,
  sendBrowserWalletPayment,
} from '../lib/checkout';
import { cn, formatTokenUnits } from '../lib/utils';

type QrMode = 'uri' | 'address';

type UnifiedSelection =
  | { kind: 'none' }
  | { kind: 'rail'; data: ChooseUnifiedRailResponse }
  | { kind: 'card'; data: CardOnrampSessionResponse }
  | { kind: 'whop'; data: WhopSessionResponse };

function CheckoutStepper({ status }: { status: string }) {
  const t = text.standalone.checkout.steps;
  const st = status.toLowerCase();
  const step1 = st === 'pending' || st === 'scanning';
  const step2 = st === 'detected' || st === 'confirming';
  const step3 = isPaymentPaid(st);
  const steps = [
    { label: t.waiting, active: step1 },
    { label: t.confirming, active: step2 },
    { label: t.complete, active: step3 },
  ];
  return (
    <div className="my-3 flex flex-wrap gap-2" aria-label="Payment progress">
      {steps.map((s) => (
        <span
          key={s.label}
          className={cn(
            'rounded-full px-3 py-1 text-xs font-bold',
            s.active ? 'bg-accent text-on-accent' : 'bg-neutral-bg text-muted',
          )}
        >
          {s.label}
        </span>
      ))}
    </div>
  );
}

function closedReasonFor(payment: Payment | undefined, countdownKind: string, st: string): string {
  const r = text.standalone.checkout.closedReasons;
  if (!payment) return r.loadFailed;
  if (countdownKind === 'unavailable') return r.expiryUnavailable;
  if (st === 'cancelled') return r.cancelled;
  if (st === 'expired' || countdownKind === 'expired') return r.expired;
  return r.closedOrPaid;
}

function formatPaymentAmount(raw: string | undefined, decimals: number | undefined, sym: string): string {
  if (sym === text.common.unavailable) return text.common.unavailable;
  const formatted = formatTokenUnits(raw ?? '', decimals);
  return formatted === text.common.unavailable ? text.common.unavailable : `${formatted} ${sym}`;
}

function PaymentLedger({
  payment,
  countdownLabel,
  closedVia,
}: {
  payment: Payment;
  countdownLabel: string;
  closedVia?: string | null;
}) {
  const l = text.standalone.checkout.ledger;
  const dec = payment.tokenDecimals;
  const sym =
    typeof payment.tokenSymbol === 'string' && payment.tokenSymbol
      ? payment.tokenSymbol
      : text.common.unavailable;
  const decimalsAvailable = formatTokenUnits('0', dec) !== text.common.unavailable;
  const digits = /^\d+$/;
  const smallestUnits =
    decimalsAvailable &&
    typeof payment.remainingAmount === 'string' &&
    digits.test(payment.remainingAmount) &&
    typeof payment.expectedAmount === 'string' &&
    digits.test(payment.expectedAmount)
      ? fill(l.smallestUnitsValue, {
          remaining: payment.remainingAmount,
          expected: payment.expectedAmount,
        })
      : text.common.unavailable;

  const feeMode =
    payment.feePayerMode === 'customer_pays'
      ? l.feeCustomer
      : payment.feePayerMode === 'merchant_absorbs'
        ? l.feeMerchant
        : text.common.unavailable;

  return (
    <div className="my-4">
      <LedgerRow label={l.amountRemaining}>
        <strong className="num">{formatPaymentAmount(payment.remainingAmount, dec, sym)}</strong>
      </LedgerRow>
      <LedgerRow label={l.smallestUnits}>
        <span className="text-sm wrap-anywhere">{smallestUnits}</span>
      </LedgerRow>
      <LedgerRow label={l.receivedSoFar}>
        <span className="num">{formatPaymentAmount(payment.receivedAmount, dec, sym)}</span>
      </LedgerRow>
      <LedgerRow label={l.confirmations}>
        <span className="num">
          {Number.isSafeInteger(payment.confirmations) ? String(payment.confirmations) : text.common.unavailable}
        </span>
      </LedgerRow>
      <LedgerRow label={l.network}>
        <strong>{chainName(payment.chainId)}</strong>
      </LedgerRow>
      <LedgerRow label={l.order}>
        <span className="wrap-anywhere">{payment.orderId || text.common.unavailable}</span>
      </LedgerRow>
      <LedgerRow label={l.whoPaysFee}>
        <span>{feeMode}</span>
      </LedgerRow>
      <LedgerRow label={l.timeLeft}>
        <strong className="num">{countdownLabel}</strong>
      </LedgerRow>
      {closedVia ? (
        <LedgerRow label={l.closedVia}>
          <span>{closedVia}</span>
        </LedgerRow>
      ) : null}
    </div>
  );
}

function CryptoPaymentControls({
  payment,
  payable,
  qrSrc,
  qrMode,
  qrWarning,
  onQrModeChange,
  onWalletPay,
  onCopyAddress,
}: {
  payment: Payment;
  payable: boolean;
  qrSrc: string | null;
  qrMode: QrMode;
  qrWarning: string;
  onQrModeChange: (mode: QrMode) => void;
  onWalletPay: () => void;
  onCopyAddress: () => void;
}) {
  const t = text.standalone.checkout;
  return (
    <>
      <div className="my-4 flex flex-col items-center gap-3 rounded-lg border border-line bg-paper p-4 text-center">
        {qrSrc ? (
          <img src={qrSrc} width={220} height={220} alt={t.qrAlt} className="rounded-sm bg-panel p-2" />
        ) : null}
        <div className="flex flex-wrap justify-center gap-2">
          <Button
            type="button"
            size="sm"
            variant={qrMode === 'uri' ? 'primary' : 'ghost'}
            disabled={!payable}
            onClick={() => onQrModeChange('uri')}
          >
            {t.qrModeUri}
          </Button>
          <Button
            type="button"
            size="sm"
            variant={qrMode === 'address' ? 'primary' : 'ghost'}
            disabled={!payable}
            onClick={() => onQrModeChange('address')}
          >
            {t.qrModeAddress}
          </Button>
        </div>
        <p className="text-sm text-muted">{qrWarning}</p>
      </div>

      <p className="text-sm text-muted">{t.depositLabel}</p>
      <p className="my-2 rounded-sm border border-line bg-paper p-3 text-sm font-bold wrap-anywhere">
        {payment.depositAddress || text.common.unavailable}
      </p>

      <div className="mt-3 flex flex-wrap gap-2">
        <Button type="button" variant="primary" disabled={!payable} onClick={onWalletPay}>
          {payable ? t.actions.payWithWallet : t.actions.paymentClosed}
        </Button>
        <Button type="button" variant="ghost" disabled={!payable} onClick={onCopyAddress}>
          {t.actions.copyAddress}
        </Button>
        <Button asChild variant="ghost">
          <Link to="/">{t.actions.goToDashboard}</Link>
        </Button>
      </div>
    </>
  );
}

function UnifiedMethodChooser({
  checkout,
  disabled,
  busy,
  onChooseRail,
  onChooseCard,
  onChooseWhop,
}: {
  checkout: UnifiedCheckout;
  disabled: boolean;
  busy: boolean;
  onChooseRail: (rail: 'crypto' | 'fiat') => void;
  onChooseCard: () => void;
  onChooseWhop: () => void;
}) {
  const u = text.standalone.checkout.unified;
  const cryptoOpt = checkout.options.find((o) => o.rail === 'crypto');
  const fiatOpt = checkout.options.find((o) => o.rail === 'fiat');

  return (
    <div className="my-4 rounded-lg border border-line bg-paper p-4">
      <h2 className="text-base font-bold">{u.chooseTitle}</h2>
      <p className="mt-1 text-sm text-muted">{u.chooseSub}</p>
      <div className="mt-3 flex flex-wrap gap-2">
        {cryptoOpt ? (
          <Button
            type="button"
            variant="primary"
            disabled={disabled || busy}
            onClick={() => onChooseRail('crypto')}
          >
            {fill(u.cryptoButton, { symbol: cryptoOpt.tokenSymbol })}
          </Button>
        ) : null}
        {fiatOpt ? (
          <Button
            type="button"
            variant="ghost"
            disabled={disabled || busy}
            onClick={() => onChooseRail('fiat')}
          >
            {fill(u.fiatButton, {
              amount: formatTokenUnits(String(fiatOpt.amountFiatMinor), 2),
              currency: fiatOpt.currency,
            })}
          </Button>
        ) : null}
        <Button type="button" variant="ghost" disabled={disabled || busy} onClick={onChooseCard}>
          {u.cardButton}
        </Button>
        <Button type="button" variant="ghost" disabled={disabled || busy} onClick={onChooseWhop}>
          {u.whopButton}
        </Button>
      </div>
    </div>
  );
}

export function PublicCheckoutPage() {
  const { id } = useParams<{ id: string }>();
  const t = text.standalone.checkout;
  const u = t.unified;

  const [qrMode, setQrMode] = useState<QrMode>('uri');
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [statusMsg, setStatusMsg] = useState('');
  const [txLink, setTxLink] = useState<{ hash: string; url: string | null } | null>(null);
  const [selection, setSelection] = useState<UnifiedSelection>({ kind: 'none' });
  const [methodError, setMethodError] = useState('');

  const unifiedQ = useUnifiedCheckout(id);
  const unifiedNotFound =
    unifiedQ.isError && unifiedQ.error instanceof ApiError && unifiedQ.error.status === 404;
  const checkout = unifiedQ.data?.checkout;
  const paymentLookupId = checkout ? checkout.paymentId : unifiedNotFound ? id : undefined;
  const paymentQ = usePublicCheckout(paymentLookupId, { enabled: Boolean(paymentLookupId) });

  const chooseRail = useChooseUnifiedRail();
  const createCard = useCreateCardSession();
  const createWhop = useCreateWhopSession();

  const payment = paymentQ.data?.payment;
  const countdown = getCountdownState(payment?.expiresAt, nowMs);
  const payable = isPaymentPayable(payment, nowMs);
  const isUnified = Boolean(checkout);
  const unifiedOpen = checkout?.status === 'open';

  useEffect(() => {
    if (!payable) return undefined;
    const timer = setInterval(() => {
      setNowMs(Date.now());
    }, 1000);
    return () => clearInterval(timer);
  }, [payable]);

  const rawStatus = String(payment?.status ?? checkout?.status ?? '').toLowerCase();
  const displayStatus =
    countdown.kind === 'expired' && !isPaymentPaid(rawStatus) ? 'expired' : rawStatus;
  const statusLabel =
    t.statusMap[displayStatus] ??
    (unifiedQ.isLoading || paymentQ.isLoading ? t.checking : text.statusLabels.unknown);
  const statusBadgeTone =
    displayStatus === 'open' ? 'pending' : displayStatus ? statusTone(displayStatus) : 'pending';

  const loadFailed =
    (unifiedQ.isError && !unifiedNotFound) || (unifiedNotFound && paymentQ.isError) || paymentQ.isError;
  const loadErrorMessage =
    (unifiedNotFound ? paymentQ.error?.message : unifiedQ.error?.message) || paymentQ.error?.message || '';

  const handleWalletPay = async () => {
    if (!payment) return;
    setTxLink(null);
    try {
      const res = await sendBrowserWalletPayment(payment);
      if (res.outcome === 'not-payable') {
        setStatusMsg(t.messages.notPayable);
      } else if (res.outcome === 'no-wallet') {
        setStatusMsg(t.messages.noWallet);
      } else if (res.outcome === 'changed') {
        setStatusMsg(t.messages.changed);
        void paymentQ.refetch();
      } else {
        setStatusMsg(t.messages.sentPrefix);
        setTxLink({ hash: res.txHash, url: res.explorerUrl });
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setStatusMsg(fill(t.messages.walletFailed, { message: msg }));
    }
  };

  const handleCopyAddress = async () => {
    if (!payment || !isPaymentPayable(payment)) {
      setStatusMsg(t.closedReasons.expired);
      return;
    }
    await navigator.clipboard.writeText(payment.depositAddress || '');
    setStatusMsg(t.messages.addressCopied);
  };

  const handleChooseRail = (rail: 'crypto' | 'fiat') => {
    if (!checkout) return;
    setMethodError('');
    chooseRail.mutate(
      { id: checkout.id, rail },
      {
        onSuccess: (data) => setSelection({ kind: 'rail', data }),
        onError: (err) =>
          setMethodError(fill(u.methodRefused, { method: rail, reason: err.message })),
      },
    );
  };

  const handleChooseCard = () => {
    if (!checkout) return;
    setMethodError('');
    createCard.mutate(checkout.id, {
      onSuccess: (data) => setSelection({ kind: 'card', data }),
      onError: (err) =>
        setMethodError(fill(u.methodRefused, { method: u.cardButton, reason: err.message })),
    });
  };

  const handleChooseWhop = () => {
    if (!checkout) return;
    setMethodError('');
    createWhop.mutate(checkout.id, {
      onSuccess: (data) => setSelection({ kind: 'whop', data }),
      onError: (err) =>
        setMethodError(fill(u.methodRefused, { method: u.whopButton, reason: err.message })),
    });
  };

  const countdownLabel =
    countdown.kind === 'counting'
      ? countdown.formatted
      : countdown.kind === 'expired'
        ? t.ledger.expired
        : text.common.unavailable;

  const cryptoQrUrl =
    payment && payable
      ? '/api/checkout/' + encodeURIComponent(payment.id) + '/qr.svg?mode=' + encodeURIComponent(qrMode)
      : null;

  const cryptoQrWarning = !payable
    ? closedReasonFor(payment, countdown.kind, rawStatus)
    : qrMode === 'address'
      ? t.qrAddressWarning
      : t.qrUriHelp;

  const methodBusy = chooseRail.isPending || createCard.isPending || createWhop.isPending;

  return (
    <Panel>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h1 className="text-xl font-extrabold">{t.title}</h1>
        <Badge tone={statusBadgeTone}>{statusLabel}</Badge>
      </div>
      <p className="mt-1 text-sm text-muted">{t.sub}</p>

      <CheckoutStepper status={displayStatus} />

      {loadFailed ? (
        <>
          <p className="my-3 text-sm text-muted">{t.closedReasons.loadFailed}</p>
          <div className="mt-3 flex flex-wrap gap-2">
            <Button type="button" variant="primary" disabled>
              {t.actions.paymentClosed}
            </Button>
            <Button type="button" variant="ghost" disabled>
              {t.actions.copyAddress}
            </Button>
            <Button asChild variant="ghost">
              <Link to="/">{t.actions.goToDashboard}</Link>
            </Button>
          </div>
          <p className="mt-3 text-sm text-danger wrap-anywhere" role="status">
            {fill(t.messages.loadError, { message: loadErrorMessage })}
          </p>
        </>
      ) : null}

      {!loadFailed && isUnified && checkout ? (
        <>
          {!unifiedOpen ? (
            <p className="my-3 text-sm font-bold text-danger" role="status">
              {t.closedReasons.unifiedClosed}
            </p>
          ) : null}

          {unifiedOpen && selection.kind === 'none' ? (
            <div className="my-4 flex flex-col items-center gap-3 rounded-lg border border-line bg-paper p-4 text-center">
              <img
                src={'/api/checkout/unified/' + encodeURIComponent(checkout.id) + '/qr.svg'}
                width={220}
                height={220}
                alt={t.qrAlt}
                className="rounded-sm bg-panel p-2"
              />
              <p className="text-sm text-muted">{t.qrUnifiedHelp}</p>
            </div>
          ) : null}

          <UnifiedMethodChooser
            checkout={checkout}
            disabled={!unifiedOpen}
            busy={methodBusy}
            onChooseRail={handleChooseRail}
            onChooseCard={handleChooseCard}
            onChooseWhop={handleChooseWhop}
          />

          {methodError ? (
            <p className="my-3 text-sm font-bold text-danger wrap-anywhere" role="alert">
              {methodError}
            </p>
          ) : null}

          {selection.kind === 'rail' && selection.data.rail === 'fiat' && unifiedOpen ? (
            <div className="my-4 rounded-lg border border-line bg-paper p-4">
              <h2 className="text-base font-bold">{u.upiHeading}</h2>
              <div className="mt-3 flex flex-col items-center gap-3 text-center">
                <img
                  src={selection.data.qrSvgUrl}
                  width={220}
                  height={220}
                  alt={u.upiAlt}
                  className="rounded-sm bg-panel p-2"
                />
              </div>
              <p className="mt-3 text-sm text-muted">{u.upiPayloadLabel}</p>
              <p className="my-2 rounded-sm border border-line bg-panel p-3 text-sm font-bold wrap-anywhere">
                {selection.data.upiPayload}
              </p>
              <Button
                type="button"
                variant="ghost"
                onClick={async () => {
                  await navigator.clipboard.writeText(
                    selection.kind === 'rail' && selection.data.rail === 'fiat'
                      ? selection.data.upiPayload
                      : '',
                  );
                  setStatusMsg(t.messages.upiCopied);
                }}
              >
                {t.actions.copyUpi}
              </Button>
            </div>
          ) : null}

          {selection.kind === 'card' && unifiedOpen ? (
            <div className="my-4 rounded-lg border border-line bg-paper p-4">
              <h2 className="text-base font-bold">{u.cardHeading}</h2>
              <LedgerRow label={u.cardProviderLabel}>
                <span>{selection.data.provider}</span>
              </LedgerRow>
              <LedgerRow label={u.cardStatusLabel}>
                <span>{selection.data.session.status}</span>
              </LedgerRow>
              <p className="mt-2 text-sm text-muted">{selection.data.providerFeeNote}</p>
              <div className="mt-3">
                <Button asChild variant="primary">
                  <a href={selection.data.widgetUrl} target="_blank" rel="noopener noreferrer">
                    {t.actions.openCardWidget}
                  </a>
                </Button>
              </div>
            </div>
          ) : null}

          {selection.kind === 'whop' && unifiedOpen ? (
            <div className="my-4 rounded-lg border border-line bg-paper p-4">
              <h2 className="text-base font-bold">{u.whopHeading}</h2>
              <LedgerRow label={u.whopStatusLabel}>
                <span>{selection.data.session.status}</span>
              </LedgerRow>
              {selection.data.providerFees?.note ? (
                <LedgerRow label={u.whopFeesLabel}>
                  <span>{selection.data.providerFees.note}</span>
                </LedgerRow>
              ) : null}
              {selection.data.feeNote ? (
                <p className="mt-2 text-sm text-muted">{selection.data.feeNote}</p>
              ) : null}
              {selection.data.purchaseUrl ? (
                <div className="mt-3">
                  <Button asChild variant="primary">
                    <a href={selection.data.purchaseUrl} target="_blank" rel="noopener noreferrer">
                      {t.actions.openWhopCheckout}
                    </a>
                  </Button>
                </div>
              ) : null}
            </div>
          ) : null}
        </>
      ) : null}

      {!loadFailed && payment ? (
        <>
          {!isUnified || (selection.kind === 'rail' && selection.data.rail === 'crypto') ? (
            <CryptoPaymentControls
              payment={payment}
              payable={payable}
              qrSrc={cryptoQrUrl}
              qrMode={qrMode}
              qrWarning={cryptoQrWarning}
              onQrModeChange={setQrMode}
              onWalletPay={() => {
                void handleWalletPay();
              }}
              onCopyAddress={() => {
                void handleCopyAddress();
              }}
            />
          ) : null}

          <div className="mt-4">
            <h2 className="text-base font-bold">{t.splitHeading}</h2>
            <SplitRail payment={payment} />
          </div>

          <PaymentLedger
            payment={payment}
            countdownLabel={countdownLabel}
            closedVia={checkout?.closedVia}
          />
        </>
      ) : null}

      {statusMsg || txLink ? (
        <p className="mt-3 text-sm text-muted wrap-anywhere" role="status">
          {statusMsg}
          {txLink ? (
            txLink.url ? (
              <a
                href={txLink.url}
                target="_blank"
                rel="noopener noreferrer"
                className="font-bold text-accent underline"
              >
                {txLink.hash}
              </a>
            ) : (
              <span>{txLink.hash}</span>
            )
          ) : null}
        </p>
      ) : null}
    </Panel>
  );
}
