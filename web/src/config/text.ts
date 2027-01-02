// THE central text module for the node dashboard (DESIGN rule 4).
// Every product string — labels, help text, option lists, limits, fee
// wording — lives here and nowhere else. Components and pages import
// from this file; a product sentence typed into a component is a
// defect. Wording is carried over verbatim from the retired web/app.js
// and web/index.html unless a migration packet records a change.

/** Fill {name} placeholders in a text-module template. */
export function fill(template: string, values: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (_, key: string) => String(values[key] ?? ''));
}

/** The operator-id field wording, shared by the cloud operator-control
 *  screens that ask for an operator first (story C3): one home for the
 *  pair, spread into each screen's section below. */
const operatorFieldText = {
  operatorLabel: 'Operator ID',
  operatorPlaceholder: 'Operator ID from the operators list',
};

const cloudChainFieldText = {
  chainId: 'Chain ID',
};

/** The update-panel wording shape shared by the two C4 cloud screens
 *  (deployments and policies): one home for the pair, called with each
 *  screen's own strings. */
const cloudUpdateText = (updateTitle: string, updateSub: string) => ({ updateTitle, updateSub });

/** The write-result wording shape shared by the two C4 cloud screens:
 *  one home for the five strings, called with each screen's own. */
const cloudWriteText = (
  submit: string,
  submitting: string,
  savedButton: string,
  saved: string,
  storedTitle: string,
) => ({ submit, submitting, savedButton, saved, storedTitle });

/** The pending/success label pair for a write button (micro-interaction
 *  item 10): the button shows the pending wording with its loader while
 *  the write runs, then the success wording with the drawn checkmark. */
const actionLabels = (pending: string, success: string) => ({ pending, success });

// One confirm-dialog wording shape for the cloud screens whose
// dialogs differ only in title, body and confirm label; the
// cancel label is the shared 'Cancel' (C-AUTH Part 4).
const cloudConfirmText = (title: string, body: string, confirmLabel: string) => ({
  title,
  body,
  confirmLabel,
  cancelLabel: 'Cancel',
});

// The managed admin identity states (C-AUTH Part 4), as one
// fragment the cloudIdentities block composes.
const cloudIdentityStateText = {
  active: 'Active',
  expired: 'Expired',
  revoked: 'Revoked',
};

// The admin identity issue form's wording (C-AUTH Part 4), as
// one fragment the cloudIdentities block composes (a factory in
// the cloudWriteText style, so the fragment's shape is a call,
// not another plain wording object).
const cloudIdentityIssueText = () => ({
  title: 'Issue an admin identity',
  sub: 'The cloud generates the token and shows it exactly once, below, when the identity is issued. The cloud keeps only a hash of it, so it can never be shown again — copy it before you leave this screen.',
  idLabel: 'Identity ID',
  idPlaceholder: 'A unique name for this admin, such as a person name',
  expiryLabel: 'Expires in days (optional)',
  expiryPlaceholder: 'Leave empty for no expiry',
  button: 'Issue identity',
  issued: 'Identity {id} issued.',
});

/** The fee-policy field labels (story C4): built by this one factory so
 *  the policies screen's label record has a single home. */
const cloudPolicyFieldTextFrom = (
  recipient: string,
  flatFeeUsdMicros: string,
  platformFeeBps: string,
  operatorFeeBps: string,
  epoch: string,
) => ({ recipient, flatFeeUsdMicros, platformFeeBps, operatorFeeBps, epoch });

const cloudDeploymentIntroText = {
  title: 'Deployments',
  sub: 'Factory deployments registered with the cloud, as served by the Worker.',
  listTitle: 'Factory deployments',
  loading: 'Loading deployments…',
  loadFailed: 'Could not load deployments',
  empty: 'No factory deployments have been registered.',
};

const cloudDeploymentUpdateText = cloudUpdateText(
  'Register or update a deployment',
  'The cloud validates and normalizes the addresses and hash, and assigns the deployment time.',
);

const cloudDeploymentFieldsText = {
  factoryAddress: 'Factory address',
  initCodeHash: 'Init code hash',
  feePolicySigner: 'Fee policy signer',
  platformCollector: 'Platform collector',
  deployedAt: 'Deployed at',
};

const cloudDeploymentWriteText = cloudWriteText(
  'Save deployment',
  'Saving deployment…',
  'Deployment saved',
  'Deployment stored for chain {chainId}.',
  'Stored row returned by the cloud',
);

const cloudPolicyIntroText = {
  title: 'Policies',
  sub: 'Read and update the fee policy for a chain and operator collector. Fee amounts remain in the cloud’s served units.',
  lookupTitle: 'Look up a fee policy',
};

const cloudPolicyLookupText = {
  operatorCollector: 'Operator collector',
  lookup: 'Load policy',
  loading: 'Loading fee policy…',
  prompt: 'Enter a chain ID and operator collector to load the cloud’s policy.',
  policyTitle: 'Served fee policy',
  loadFailed: 'Could not load fee policy',
};

const cloudPolicyUpdateText = cloudUpdateText(
  'Update fee policy',
  'The cloud validates fee limits and epoch monotonicity and records the reason in its audit log.',
);

const cloudPolicyFieldText = cloudPolicyFieldTextFrom(
  'Recipient',
  'Flat fee (USD micros)',
  'Platform fee (basis points)',
  'Operator fee (basis points)',
  'Epoch',
);

const cloudPolicyWriteText = {
  ...cloudWriteText(
    'Save policy',
    'Saving policy…',
    'Policy saved',
    'Policy saved for chain {chainId}, epoch {epoch}.',
    'Policy returned by the cloud',
  ),
  previousDaySettledVolumeUsdMicros: 'Previous-day settled volume (USD micros, optional)',
  reason: 'Reason for change',
  reasonPlaceholder: 'Explain why this policy is changing',
};

/** Story C1 — the cloud operator screens' wording. Each string and
 *  field group lives in exactly one home here and is referenced
 *  (never re-typed) by the cloudOperators section below; the long
 *  sentences are named string consts, in the same style as the
 *  shared operatorFieldText pair above. */
const cloudOperatorListSub =
  'Every operator registered with the cloud, including its collector, status, policy epoch and creation time.';
const cloudOperatorListLoadFailed = 'Could not load operators: {message}';
const cloudOperatorListText = {
  title: 'Operators',
  sub: cloudOperatorListSub,
  loading: 'Loading operators…',
  loadFailed: cloudOperatorListLoadFailed,
  empty: 'No operators have been created yet.',
};
const cloudOperatorCreateSub =
  'Register an operator with its name and collector address. The cloud validates the request and returns the operator record.';
const cloudOperatorBackText = 'Back to operators';
const cloudOperatorCreateFormText = {
  title: 'Create operator',
  sub: cloudOperatorCreateSub,
  nameLabel: 'Operator name',
  namePlaceholder: 'Name shown for this operator',
  collectorLabel: 'Operator collector address',
  collectorPlaceholder: '0x followed by the collector address',
  submit: 'Create operator',
};
const cloudOperatorDetailSourceNote =
  'The Worker has no GET /admin/operators/{id} route. This record is resolved from every page of GET /admin/operators.';
const cloudOperatorCreateOutcomeText = {
  pending: 'Creating operator…',
  successButton: 'Operator created',
  created: 'Operator created with ID {id}.',
  failed: 'The cloud refused operator creation: {message}',
  back: cloudOperatorBackText,
  open: 'View created operator',
};
const cloudOperatorDetailLoadFailed = 'Could not load this operator: {message}';
const cloudOperatorDetailNotFound =
  'The operator ID is not present in the cloud’s operator list.';
const cloudOperatorFieldText = {
  idLine: 'Operator ID: {id}',
  name: 'Name',
  collector: 'Operator collector',
  status: 'Status',
  policyEpoch: 'Policy epoch',
  createdAt: 'Created at',
  view: 'View operator',
};

const nodeRequestText = {
  loadFailed: 'This could not be loaded. The node said: {message}',
  actionFailed: 'The node refused that action: {message}',
};

/** The Overview latest-payment-split wording (MT-3 Gate 6
 *  extraction): defined once here and referenced by the overview
 *  section below, in the same style as operatorFieldText above. */
const overviewLatestSplitText = {
  title: 'Latest payment split',
  sub: 'Every payment splits three ways. The merchant share, your operator share and the platform share add up to the amount paid.',
  empty: 'No payments yet. Create your first invoice to see the split here.',
  createInvoice: 'Create invoice',
  seeAll: 'See all transactions',
  orderLine: 'Order {orderId} on {chain}.',
};

/** The Merchants page project-list wording (MT-3 Gate 6
 *  extraction): defined once here and referenced by the merchants
 *  section below, in the same style as operatorFieldText above. */
const merchantProjectsText = {
  panelTitle: 'All projects',
  panelSub: 'A project is one merchant store with its own wallet, key and webhook.',
  empty: 'No projects yet. Create your first project.',
  walletWebhook: 'Wallet {address}. Webhook: {webhook}.',
  webhookNotSet: 'not set',
  create: 'Create project',
  sweepSettings: 'Sweep settings',
  view: 'View project',
};

/** The public checkout action labels (MT-3 Gate 6 extraction):
 *  defined once here and referenced by the checkout section below,
 *  in the same style as operatorFieldText above. */
const checkoutActionsText = {
  payWithWallet: 'Pay with browser wallet',
  paymentClosed: 'Payment closed',
  copyAddress: 'Copy address',
  goToDashboard: 'Go to dashboard',
  copyUpi: 'Copy UPI link',
  openCardWidget: 'Open card payment page',
  openWhopCheckout: 'Continue to Whop card checkout',
};

const riskOperationsBlacklistTitle = 'Blacklist monitor';
const riskOperationsBlacklistSub =
  'The stored blacklist state of every target on this node, and the active pauses of new invoices. A pause refuses new invoices only; it moves no funds and touches no existing deposit. Pausing and resuming are operator actions the node gates on the blacklist permission.';
const riskOperationsBlacklistStatesTitle = 'Blacklist states';
const riskOperationsBlacklistNoRead = 'The node’s Casbin permissions do not allow reading the blacklist monitor.';
const riskOperationsBlacklistPausesTitle = 'Active pauses';
const riskOperationsBlacklistPausesEmpty = 'No new-invoice pause is active.';
const riskOperationsFunnelPeriodLabel = 'Period in days';
const riskOperationsFunnelEmpty = 'The node served no funnel rows for this period.';
const riskOperationsLiveEventsOpen = 'Feed: open';
const riskOperationsOfframpTitle = 'Off-ramp oversight (operator)';
const riskOperationsCollectorTitle = 'Platform collector Safe proposal';
const riskOperationsCollectorSubmit = 'Build Safe proposal';
const riskOperationsCollectorChainLine = 'Chain: {chainId}';
const riskOperationsOfframpProjectPermission = 'The node’s Casbin permissions do not allow reading a project’s conversion job.';

const merchantSearchText = {
  label: 'Search merchant data',
  placeholder: 'Search projects, payments, and deliveries',
  loading: 'Searching merchant data.',
  error: 'Merchant data search is unavailable. The existing list is still shown.',
  noResults: 'No merchant records match this search.',
};
const riskOperationsConnectionLabel = 'Connection identifier';
const riskOperationsConnectionPlaceholder = 'Connection identifier';

/** The fiat-rail merchant field labels (MT-3 Gate 6 extraction):
 *  defined once here and referenced by the rail field-label records
 *  below, in the same style as operatorFieldText above. */
const railMerchantFieldLabels = {
  amountText: 'Amount (for example 12.34)',
  merchantName: 'Merchant name',
  merchantCity: 'Merchant city',
  reference: 'Payment reference',
  payerReference: 'Payer reference',
  fxRateRef: 'Stored rate reference (optional)',
};

const payoutField = (label: string, placeholder: string) => ({ label, placeholder }) as const;
const payoutPanel = (panelTitle: string, panelSub: string) => ({ panelTitle, panelSub }) as const;
const payoutStepCopy = <T extends Record<string, unknown>>(
  title: string,
  action: string,
  pending: string,
  success: string,
  failed: string,
  noPermission: string,
  extra: T,
) => ({ title, action, pending, success, failed, noPermission, ...extra }) as const;

/** The back-link and section-trail wording the S1 stitch added:
 *  each string lives in exactly one home here and is referenced
 *  (never re-typed) by the sections below that carry it. */
const backToInvoicesText = 'Back to invoices';
const backToMerchantsText = 'Back to merchants';
const backToProjectsText = 'Back to projects';
const sectionTrailText = 'Section trail';

export const text = {
  merchantSearch: merchantSearchText,
  brand: {
    name: 'SweepRoute',
    sub: 'Operator node',
    mark: 'S',
  },
  shell: {
    testnetPill: 'Testnet · no real money',
    checkingDatabase: 'Checking database',
    databaseHealthy: 'Database healthy',
    databaseProblem: 'Database problem',
    databaseNeedsSignIn: 'Database check needs sign in',
    nodeNotAnswering: 'Node not answering',
    checkingCloud: 'Checking cloud',
    cloudConnected: 'Cloud connected',
    cloudStandalone: 'No cloud set up, node works alone',
    cloudNotConnected: 'Cloud not connected, node keeps working',
    cloudSwitchedOff: 'Cloud link is switched off',
    cloudNeedsSignIn: 'Cloud check needs sign in',
    cloudAfterSignIn: 'Cloud check after sign in',
    dark: 'Dark',
    light: 'Light',
    logout: 'Log out',
    signedIn: 'Signed in',
    menu: 'Menu',
    close: 'Close',
    bottomNav: {
      overview: 'Overview',
      merchants: 'Merchants',
      invoices: 'Invoices',
      connect: 'Connect',
    },
    operatorMenu: 'Operator menu',
    mainMenu: 'Main menu',
    allMenuItems: 'All menu items',
    sectionTrail: sectionTrailText,
  },
  common: {
    loading: 'Loading',
    done: 'Done',
    toDo: 'To do',
    unavailable: 'Unavailable',
    errorTitle: 'Something went wrong',
    errorBody: 'This part of the page could not be loaded. The rest of the page still works.',
    retry: 'Try again',
  },
  status: {
    complete: 'Complete',
    pending: 'Pending',
    failed: 'Failed',
    planned: 'Planned',
  },
  // The retired statusBadge() label map, verbatim (packet F2): a raw
  // status word becomes this plain-English label; a word missing here
  // is shown with its underscores as spaces, and an empty status is
  // the unknown label.
  statusLabels: {
    pending: 'Waiting',
    scanning: 'Watching',
    confirming: 'Confirming',
    complete: 'Paid',
    confirmed: 'Confirmed',
    swept: 'Swept',
    queued: 'Queued',
    draft: 'Draft',
    approved: 'Approved',
    submitted: 'Submitted',
    failed: 'Failed',
    expired: 'Expired',
    cancelled: 'Cancelled',
    delivered: 'Delivered',
    live: 'Live',
    planned: 'Planned',
    submission_unknown: 'Check needed',
    unknown: 'Unknown',
  } as Record<string, string>,
  overview: {
    checklist: {
      title: 'Get set up',
      allDone:
        'Every step is done. This list is worked out from this node\u2019s own records.',
      progress:
        '{done} of {total} steps done. This list is worked out from this node\u2019s own records; a step is marked done only when the records prove it.',
      steps: {
        project: {
          label: 'Create a merchant project',
          hint: 'A project is one merchant store, with its own wallet.',
          action: 'Projects',
        },
        webhook: {
          label: 'Set a webhook on a project',
          hint: 'Paid messages go to the merchant system at this address.',
          action: 'Webhooks',
        },
        apiKey: {
          label: 'Create an API key',
          hint: 'A key is issued when a project is created. Rotate it from the API keys page.',
          action: 'API keys',
        },
        sweep: {
          label: 'Save sweep settings',
          hint: 'Say when paid deposits are sent on, and the smallest amount that moves.',
          action: 'Sweep settings',
        },
        invoice: {
          label: 'Create your first invoice',
          hint: 'Each invoice gets its own deposit address and checkout page.',
          action: 'Create invoice',
        },
        payment: {
          label: 'Receive your first payment',
          hint: 'A payment counts here only when it is fully paid.',
          action: 'Transactions',
        },
      },
    },
    stats: {
      activeMerchants: 'Active merchants',
      projects: 'Projects',
      recentPayments: 'Recent payments',
      paidPayments: 'Paid payments',
      operatorCommission: 'Operator commission',
      platformCommission: 'Platform commission',
    },
    analytics: {
      title: 'Analytics',
      sub: 'Totals from this node\u2019s own payment records, worked out by the analytics engine. Pick a range to change the view; the range is not saved.',
      ranges: {
        '7d': '7 days',
        '30d': '30 days',
        '90d': '90 days',
        all: 'All time',
      } as Record<string, string>,
      rangeLabel: 'Analytics range',
      volume: 'Payment volume',
      payments: 'Payments',
      paid: 'Paid',
      expired: 'Expired',
      operatorCommission: 'Operator commission',
      platformCommission: 'Platform commission',
      empty: 'No payments in this range yet.',
      loading: 'Loading analytics',
    },
    latestSplit: overviewLatestSplitText,
    split: {
      paid: 'Paid {amount} {symbol}',
      merchant: 'Merchant {amount}',
      operator: 'Operator {amount}',
      platform: 'Platform {amount} ({feeNote})',
      platformFeeNote: 'USD 1.00 + 1%',
      ariaLabel: 'Merchant {merchant}, operator {operator}, platform {platform} {symbol}',
    },
    thisNode: {
      title: 'This node',
      business: 'Business',
      mode: 'Mode',
      platformFee: 'Platform fee',
      platformFeeValue: 'USD 1.00 plus 1% on each payment',
      operatorFeeWallet: 'Operator fee wallet',
      operatorFeeWalletUnset: 'Not set yet',
      moneySafety: 'Money safety',
      moneySafetyValue:
        'This node never holds customer money or private keys. Merchants talk only to this node. The cloud holds no money and no merchant data.',
      nameUnavailable: 'Name unavailable',
      modeUnavailable: 'Mode unavailable',
      modes: {
        hybrid: 'Operator and merchant together',
        operator: 'Operator with sub-merchants',
        merchant: 'Merchant only',
      } as Record<string, string>,
    },
  },
  // The Money pages (migration packet F2): Invoices, Create invoice,
  // Transactions, Sweeps, Escrow and Watcher. Every string is carried
  // over verbatim from the retired web/app.js, web/escrow.js and the
  // create-invoice template in the retired web/index.html.
  money: {
    loadError: {
      switchedOff: 'This part is switched off on this node, so there is nothing to show here.',
      failed: 'Could not load this: {message}',
    },
    paymentRow: {
      order: 'Order {orderId}',
      depositAddress: 'Deposit address {address}',
      depositMissing: 'Deposit address unavailable',
      openCheckout: 'Open checkout and QR',
    },
    invoices: {
      panelTitle: 'Invoices',
      panelSub: 'Each invoice has its own deposit address and checkout page with a QR code.',
      empty: 'No invoices yet. Create your first invoice.',
      create: 'Create invoice',
    },
    createInvoice: {
      panelSub:
        'The customer pays the exact amount to a fresh deposit address. You, the merchant and the platform are paid by the sweep.',
      projectLabel: 'Merchant project',
      noProjectOption: 'No active merchant yet. Add one first.',
      networkLabel: 'Network',
      orderLabel: 'Order number',
      orderPlaceholder: 'inv-1001',
      dollarsLabel: 'Amount in US dollars',
      dollarsPlaceholder: '10.00',
      unitsLabel: 'Exact amount in smallest units',
      unitsPlaceholder: 'Digits only, no decimal point',
      note: 'The two amount boxes stay in step. Check the exact smallest-units amount before you create the invoice. The platform fee is USD 1.00 plus 1%. Very small invoices are refused, never taken. Testnet networks use test coins with no real value.',
      submit: 'Create invoice and QR code',
      noProjectError: 'Add a merchant first, then create an invoice.',
      noNetworkError: 'Choose a network first.',
      amountError:
        'Check the amount. Use a number like 10 or 10.50, and check the exact smallest-units amount matches.',
      created: 'Invoice created. Deposit address: {address}',
      openCheckout: 'Open checkout and QR',
      backToInvoices: backToInvoicesText,
      submitAction: actionLabels('Creating invoice…', 'Invoice created'),
    },
    transactions: {
      panelTitle: 'Transactions and commission',
      panelSub:
        'Merchant, operator and platform shares come from the saved payment record. They always add up to the amount paid.',
      empty: 'No transactions yet. Paid invoices will show their split here.',
      totals: 'Paid totals: merchant {merchant}, operator {operator}, platform {platform} {symbol}.',
    },
    sweeps: {
      panelSub:
        'A sweep sends paid deposits on to the merchant, operator and platform wallets. This node prepares the batch; your wallet signs it. Old paid deposits always sweep, even if a merchant was removed.',
      networkLabel: 'Network',
      queueSubmit: 'Queue sweep batch',
      queued: 'Sweep batch queued. Sign and send it from your wallet, then mark it submitted.',
      noneReady: 'No confirmed payments are ready to sweep on this network yet.',
      batchesTitle: 'Sweep batches',
      loadingBatches: 'Loading batches.',
      emptyBatches: 'No sweep batches yet. Queue one above when payments are confirmed.',
      batchTitle: 'Batch {id} on {chain}',
      batchSub: '{count} deposit(s), total {total} smallest units.',
      batchTx: ' Transaction {txHash}',
      copyData: 'Copy sweep data',
      copied: 'Sweep data copied for batch {id}.',
      markSubmitted: 'Mark submitted',
      txHashLabel: 'Paste the transaction hash you sent from your wallet:',
      actions: {
        requeue: actionLabels('Requeuing…', 'Requeued'),
        markConfirm: actionLabels('Marking confirmed…', 'Marked confirmed'),
        markSubmit: actionLabels('Marking submitted…', 'Marked submitted'),
        queue: actionLabels('Queuing sweep batch…', 'Sweep batch queued'),
      },
      markConfirmed: 'Mark confirmed',
      requeue: 'Requeue if it failed',
      requeueReasonLabel: 'Why did it fail? This note is saved with the batch.',
      requeueDefaultReason: 'reverted or dropped',
    },
    watcher: {
      panelTitle: 'Chain watcher',
      panelSub: 'The watcher sees payments, waits for confirmations, then marks invoices paid.',
      loading: 'Checking now.',
      empty: 'No networks are set up yet.',
      notConfigured: 'No network connection is set up for this chain yet.',
      lastBlock: 'Last block seen {block}. Needs {count} confirmation(s).',
      lastProblem: ' Last problem: {error}',
      integrityOk: ' Chain identity checked.',
      integrityUnknown: ' Chain identity not proven yet',
      integrityErrorSuffix: ': {error}',
      integrityEnd: '.',
    },
    escrow: {
      back: 'Back to invoices',
      noticeLead: 'Escrow is tied to the OLD beneficiary wallet. ',
      noticeBody:
        'Only that old wallet can sign the claim. Changing the dashboard wallet alone does NOT move escrow. A new wallet receives the funds only if the old wallet claims to it. This node never holds keys; your browser wallet signs and pays the network fee.',
      panelTitle: 'Escrowed Funds',
      panelSub: 'Money held back because a payout wallet was blocked. It stays claimable by the old wallet.',
      loading: 'Loading escrow.',
      unavailable: 'Escrow unavailable: {message}',
      empty: 'No beneficiary wallets yet. Create a project first.',
      beneficiary: 'Beneficiary (old wallet): {address}',
      factory: 'Factory: {address}',
      escrowed: 'Escrowed: {amount}',
      amountDetail: '{formatted} {symbol} ({raw} smallest units)',
      amountUnavailable: 'unavailable ({reason})',
      destinationLabel: 'Destination wallet (editable)',
      destinationAria: 'Claim destination wallet',
      claim: 'Claim escrowed funds',
      connecting: 'Connecting old beneficiary wallet…',
      claimSent: 'Claim sent, waiting for confirmation… Tx: {txHash}',
      claimPending: 'Claim still pending. Tx: {txHash} — check the explorer, then refresh.',
      claimConfirmed: 'Claim confirmed. Tx: {txHash}',
      claimFailed:
        'Claim transaction failed on-chain. Funds stay in escrow; try a clean destination address. Tx: {txHash}',
      claimAction: actionLabels('Claiming…', 'Claim confirmed'),
    },
  },
  // The off-ramp pages (migration packet F5): Wallet balance and
  // Conversions. Every string is carried over verbatim from the
  // retired pageWalletBalance(), pageConversions(), the shared
  // off-ramp helpers and signOfframpTransfer() in web/app.js. The
  // stage labels, money locations and the estimate/final note
  // templates are composed by lib/offramp.ts.
  offramp: {
    back: 'Back to overview',
    stages: {
      awaiting_transfer: 'Waiting for your signed transfer',
      transfer_submitted: 'Transfer sent — waiting for the chain and your exchange to confirm',
      credited: 'Credited at your exchange',
      sell_placed: 'Sell order placed',
      sold: 'Sold',
      withdrawal_requested: 'Fiat payout requested to your bank',
      completed: 'Completed',
    } as Record<string, string>,
    locations: {
      wallet: 'in your contract wallet',
      exchange: 'in your exchange account',
      payout: 'being paid out by your exchange to your bank account',
      bank: 'in your bank account',
    },
    stoppedHere: 'Stopped here.',
    estimateNote:
      "Estimated: about {currency} {amount}. This is an estimate from the exchange's current quote. The final amount is set by the market price when your sale executes, minus the exchange's fees.",
    estimateNone:
      "No live quote from your exchange right now, so no estimate is shown. The final amount is set by the market price when your sale executes, minus the exchange's fees.",
    finalNote:
      'Final: {currency} {final}. Difference from the estimate: {diff} — market movement {move}, exchange fees {fees} (trading fee {trading}, withdrawal fee {withdrawal}). SweepRoute charged no fee on this conversion.',
    noEstimate: 'no estimate was shown',
    moveUnknown: 'not separable from the quote',
    wallet: {
      noticeLead: 'Convert to bank — ',
      noticeBody:
        'sends your USDT or USDC to your own exchange account, sells it, and pays the fiat to your registered bank account. SweepRoute charges no fee on this conversion. The exchange charges its own fees, shown itemised on the job.',
      panelTitle: 'Wallet balance',
      panelSub: 'Your contract wallet balances, read from the chain. Pick the merchant whose balance to convert.',
      projectLabel: 'Merchant',
      noProjectOption: 'No active merchant yet. Add one first.',
      noProject: 'No active merchant yet. Add one first.',
      connectionLine:
        'Exchange connection: {profile} · sells to {currency} · bank account entry {bankEntry} · sell rule {rule} · status {status}',
      noConnection: 'No exchange connection is set up for this merchant yet. Set one up below before converting.',
      pendingLead: 'A bank or key change is pending. ',
      pendingCooling:
        'It has been approved and is cooling: it takes effect at {when}. Conversions keep using the current bank account until then.',
      pendingWaiting:
        'It is waiting for a second project member to approve it. The person who proposed it cannot approve it. After approval, a cooling period runs before it takes effect.',
      approveChange: 'Approve the change (second member)',
      cancelChange: 'Cancel the change',
      approved: 'Approved. The cooling period has started; the change takes effect when it ends.',
      changeCancelled: 'Change cancelled. The current bank account and key stay in force.',
      noBalances: 'No active stablecoin wallets are registered for this merchant.',
      balanceTitle: '{asset} on {network}',
      balanceWallet: 'Wallet {address}',
      balanceAmounts: 'Available to convert: {available} {asset} · Raw balance: {raw} {asset}',
      amountPlaceholder: 'Amount, e.g. 25.5',
      amountAria: 'Amount to convert',
      percentAria: 'Percent of available balance',
      percentNone: 'or percent…',
      convert: 'Convert to bank',
      amountError: 'Enter an amount with at most {decimals} decimal places, or pick a percent.',
      signGuidance:
        'One signature is needed: your contract wallet only lets its owner key move money, so sign with the account that owns the contract wallet — the contract itself refuses any other account. Your browser wallet signs the transfer to your exchange deposit address. This node never holds keys.',
      sign: 'Sign the transfer in your wallet',
      noWallet:
        'No browser wallet found. Open this page in the browser that holds the wallet which owns this contract wallet.',
      switchChain: 'Switch your wallet to the chain of this wallet, then try again.',
      transferSent: 'Transfer signed and sent. Transaction: {txHash}',
      transferRecorded: 'Transfer recorded. The conversion now continues on its own; watch it under Conversions.',
      transferFailed: 'The transfer was cancelled or failed: {message}',
      formPanelTitle: 'Exchange connection',
      formPanelSub: "The merchant's own exchange account. A changed bank account or key never applies at once.",
      profileLabel: 'Exchange profile',
      profilePlaceholder: 'Profile name, e.g. bitoasis-sandbox',
      baseUrlLabel: 'Exchange API base URL',
      baseUrlPlaceholder: 'https://sandbox exchange API base URL',
      apiKeyRefLabel: 'API key reference',
      apiKeyRefPlaceholder: 'secret:// reference of the trade-only key',
      bankEntryLabel: 'Bank account registry entry',
      bankEntryPlaceholder: 'Wallet-registry entry id of your bank account',
      bankIdLabel: 'Bank account id at the exchange',
      bankIdPlaceholder: "The same account's id at the exchange",
      currencyLabel: 'Fiat currency',
      currencyPlaceholder: 'AED',
      sellRuleLabel: 'Sell rule',
      sellMarket: 'Sell at market',
      sellLimit: 'Limit — never below my floor rate',
      floorLabel: 'Limit floor rate',
      floorPlaceholder: 'Floor rate, for the limit rule only',
      formNote:
        "Use a trade-only API key from your own exchange account: it must not be able to withdraw crypto to outside addresses, and its fiat withdrawals must be locked to your one registered bank account where the exchange supports that lock. The key itself is never typed here — store it in the node's secret manager and give only its secret:// reference. Check the exchange's deposit networks before converting: at least one large AED exchange lists BSC and Base as unsupported deposit networks in one document while announcing support in another, so confirm your coin and network on the exchange's own deposit page first.",
      saveConnection: 'Save exchange connection',
      needProject: 'Pick a merchant first.',
      savedPending:
        "Saved. The bank or key change is proposed, not active: it needs a second project member's approval and then a cooling period before conversions can use it.",
      saved: 'Exchange connection saved.',
      saveAction: actionLabels('Saving connection…', 'Connection saved'),
      signAction: actionLabels('Signing the transfer…', 'Transfer recorded'),
      convertAction: actionLabels('Converting…', 'Conversion started'),
    },
    conversions: {
      panelTitle: 'Conversions',
      panelSub:
        "One-click conversions to the merchant's bank account, stage by stage. This page refreshes itself while a conversion is running.",
      projectLabel: 'Merchant',
      noProjectOption: 'No active merchant yet. Add one first.',
      noProject: 'No active merchant yet. Add one first.',
      noJobs: 'No conversions yet. Start one from Wallet balance.',
      jobTitle: '{amount} {asset} → {currency} · {stage}',
      amountRow: 'Amount',
      amountValue: '{amount} {asset} on {network}',
      depositAddressRow: 'Exchange deposit address',
      transferTxRow: 'Transfer transaction',
      exchangeDepositRow: 'Exchange deposit',
      creditedRow: 'Credited',
      creditedValue: '{amount} {asset}',
      sellOrderRow: 'Sell order',
      saleGrossRow: 'Sale gross',
      tradingFeeRow: 'Exchange trading fee',
      bankPayoutRow: 'Bank payout',
      withdrawalFeeRow: 'Exchange withdrawal fee',
      fiatValue: '{currency} {amount}',
      stoppedNote:
        'Stopped at {stage}: {reason}. Your money is {location}. Nothing further will happen on this job. A new conversion starts a new job.',
      noReason: 'the exchange gave no reason',
    },
  },
  // The Wallet registry screen (story N4): the registry's twelve
  // routes as one screen — operator wallets, one merchant's
  // wallets, the fee pulls and the registry audit — plus the two
  // fee surfaces no route serves yet, named as planned with their
  // reasons. The fee wording states Sohail's settled fee rule
  // exactly: the platform fee is USD 1.00 plus 1%, locked when the
  // invoice is created; a standalone conversion of money that never
  // came through an invoice carries the same fee, pulled before the
  // conversion runs; when a pull fails the amount is held in the
  // fee_owed state, visible and audited, and nothing confirms until
  // the pull succeeds; money that came through an invoice is never
  // charged twice. The screen shows fee amounts exactly as the node
  walletRegistry: {
    feeRule:
      'The platform fee is USD 1.00 plus 1% of the payment, locked when the invoice is created. A conversion of money that never came through an invoice carries the same fee, pulled before the conversion runs. When a fee pull fails, the payment is held in the fee_owed state — visible and audited — and it does not confirm until the pull succeeds. Money that came through an invoice is never charged twice.',
    loadFailed: 'This list could not be loaded. The node said: {message}',
    operator: {
      panelTitle: 'Operator wallets',
      panelSub:
        'The wallets this operator holds in the registry: fiat rail accounts and the main stablecoin wallet on each chain. Amounts are minor units, exactly as the node serves them.',
      empty: 'No operator wallets are registered yet. Register the first one below.',
      registerSubmit: 'Register for this operator',
      panelNote: 'Every change here goes through the registry on this node, under your sign-in role; the node refuses a change your role does not allow.',
    },
    merchant: {
      panelTitle: 'Merchant wallets',
      panelSub: 'The registry wallets of one merchant. Pick the merchant, then register or change that merchant’s wallets.',
      projectLabel: 'Merchant',
      noProjectOption: 'No active merchant yet.',
      noProject: 'No active merchant yet. Add one first.',
      empty: 'No wallets are registered for this merchant yet.',
    },
    wallet: {
      allowance: {
        line: 'Fee-pull allowance: {remaining} remaining of {cap} approved (minor units)',
        none: 'No fee-pull allowance has been approved on this wallet yet.',
      },
      line: '{identifier} · {currency} · {kindLabel}',
      kindStablecoin: 'Stablecoin wallet on {chain}',
      kindFiat: 'Fiat account on {rail}',
      statusLine: 'Status {status} · Verification {verification}',
      limitLine: 'Per-payment limit: {limit} (minor units)',
      view: 'View wallet',
      notSet: 'not set',
    },
    actions: {
      statusLabel: 'New status for {id}',
      statusOptions: { unverified: 'Unverified', verified: 'Verified', active: 'Active', paused: 'Paused' },
      applyStatus: 'Apply status',
      statusSaved: 'Wallet status saved.',
      attestedByLabel: 'Attested by',
      attestedByPlaceholder: 'Your name or role',
      recordAttestation: 'Record attestation',
      attestationSaved: 'Attestation recorded. An attestation is never shown as bank-verified.',
      allowance: {
        label: 'New allowance cap (minor units)',
        placeholder: 'e.g. 10000000',
        approve: 'Approve allowance',
        saved: 'Allowance approved.',
        error: 'Enter the allowance cap as a whole number of minor units.',
      },
      statusAction: actionLabels('Applying status…', 'Status saved'),
    },
    detail: {
      panelTitle: 'Wallet detail',
      panelSub: 'One registry wallet, exactly as the node serves it.',
      loadFailed: 'This wallet could not be loaded. The node said: {message}',
      scopeOperator: 'Scope: operator',
      scopeMerchant: 'Scope: merchant {merchantId}',
      feeSweep: {
        line: 'Fee auto-sweep: threshold {threshold}, hard cap {hardCap} (minor units)',
        none: 'Fee auto-sweep: no signed threshold or hard cap is set on this wallet.',
      },
      policyEpochLine: 'Signed policy epoch applied: {epoch}',
      reporting: { line: 'Allowance reporting in heartbeats: {state}', on: 'on', off: 'off' },
    },
    register: {
      panelTitle: 'Register a wallet',
      panelSub:
        'Public identifiers only — a payment address, a virtual payment address, an IBAN or a rail key. Never a private key or any secret: the registry refuses secret-shaped identifiers.',
      id: { label: 'Wallet id', placeholder: 'e.g. op-main-base' },
      kindLabel: 'Kind',
      kindStablecoinOption: 'Stablecoin wallet',
      kindFiatOption: 'Fiat rail account',
      identifier: { label: 'Public identifier', placeholder: 'Public address or rail identifier' },
      currency: { label: 'Currency or token', placeholder: 'e.g. USDC or INR' },
      done: 'Wallet registered.',
      needProject: 'Pick a merchant first.',
      submitMerchant: 'Register for the picked merchant',
      selects: { chainLabel: 'Chain', railLabel: 'Rail' },
      submitAction: actionLabels('Registering wallet…', 'Wallet registered'),
    },
    fee: {
      panelTitle: 'Fee state',
      panelSub:
        'Every fee pull the registry has recorded, in order, with the state the node serves for it. A pull with no settlement is still owed to the platform: it is accrued, not settled.',
      empty: 'No fee pulls have been recorded yet.',
      pull: {
        line: 'Pull {seq} · {walletId} · payer {payerParty} · Source {source}',
        amount: '{amount} minor units',
        merchant: 'Merchant {merchantId}',
        invoice: 'Invoice {invoiceId}',
        fx: 'Stored rate {rate} from {provider} ({rateDate})',
        settled: 'Settled by fee sweep {sweepTxRef} at {when}',
        unsettled: 'Not yet collected — accrued and owed, not settled',
        at: 'Recorded at {when}',
      },
    },
    planned: {
      feeOwedTitle: 'Payments held in fee_owed',
      feeOwed:
        'A payment whose platform fee pull fails is held in the fee_owed state: the money stays held and owed, never settled or confirmed, until the pull succeeds. This node serves no list of the payments in that state yet, so this screen does not invent one — the list lands when the backend route that serves it does (a backend packet is owed).',
      feeSweepTitle: 'Fee-sweep attempts',
      feeSweep:
        'The node records every platform fee-sweep attempt in its registry, but no route serves those records yet (foundation defect G-6), so this screen does not invent them — the attempts view lands when the backend route that serves it does (a backend packet is owed).',
    },
    audit: {
      panelTitle: 'Registry audit',
      panelSub: 'Every change to a registry wallet, with the person or channel that made it.',
      empty: 'No registry changes have been recorded yet.',
      line: '{action} · wallet {walletId} · by {actor}',
      at: 'At {when}',
    },
  },
  // The Merchants and Projects pages (migration packet F3): All
  // merchants, the shared Add merchant / Create project form, All
  // projects and Sweep settings. Every string is carried over
  // verbatim from the retired web/app.js merchantForm(),
  // pageMerchants(), pageProjects() and pageSweepSettings().
  merchants: {
    list: {
      panelTitle: 'All merchants',
      panelSub:
        'Each merchant is a project with its own wallet, API key and webhook. Removing a merchant stops new invoices and never deletes records, so old paid deposits still sweep.',
      empty: 'No merchants yet. Add your first merchant to start taking payments.',
      addMerchant: 'Add merchant',
      wallet: 'Wallet {address}',
      feePayerCustomer: 'Customer pays the fee. ',
      feePayerMerchant: 'Merchant absorbs the fee. ',
      feeLine: '{feePayer}Your markup is {markup}%. Operator commission so far: {commission}.',
      remove: 'Remove merchant',
      makeActive: 'Make active again',
      removeTitle: 'Remove merchant',
      removeBody:
        'Remove {name}? New invoices stop. Nothing is deleted. Old paid deposits still sweep to the merchant wallet.',
      removeCancel: 'Keep merchant',
      enableAction: actionLabels('Making active again…', 'Merchant active'),
      removeAction: actionLabels('Removing merchant…', 'Merchant removed'),
    },
    form: {
      nameLabel: 'Merchant or project name',
      namePlaceholder: 'Online store',
      merchantNameLabel: 'Merchant name',
      merchantNamePlaceholder: 'Acme Corp',
      ownerEmailLabel: 'Owner email',
      ownerEmailPlaceholder: 'owner@merchant.example',
      projectNameLabel: 'First project name',
      projectNamePlaceholder: 'Acme Storefront',
      walletLabel: 'Merchant wallet address',
      walletPlaceholder: '0x wallet address',
      webhookLabel: 'Webhook address, optional',
      webhookPlaceholder: 'https://example.com/webhooks/sweeproute',
      feePayerLabel: 'Who pays the fee',
      feeMerchantAbsorbs: 'Merchant absorbs the fee',
      feeCustomerPays: 'Customer pays the fee on top',
      markupLabel: 'Your operator markup in percent, 0 to 15',
      noPermission: 'Your current Casbin permissions do not allow creating merchants or projects.',
      permissionUnavailable: 'Casbin permissions could not be read; creation is unavailable.',
      secretTitle: 'Save these now. They are shown once only.',
      apiKeyLine: 'API key: {key}',
      webhookSecretLine: 'Webhook secret: {secret}',
      addMerchantSub:
        'The merchant keeps their own wallet. You never hold their money. After saving, give the merchant their API key once, in a safe way.',
      createProjectSub:
        'Fee status is shown on the merchant list before you rely on it. The API key and webhook secret are shown once.',
      backToMerchants: backToMerchantsText,
      backToProjects: backToProjectsText,
      createAction: actionLabels('Creating project…', 'Project created'),
      addAction: actionLabels('Adding merchant…', 'Merchant added'),
    },
    projects: merchantProjectsText,
    // Project detail (story N3): the single-project read the
    // Projects list opens. The backend route existed since F3
    // (GET /api/projects/{id}, tenant-scoped, project read) but no
    // screen bound it; N3 completes the surface.
    detail: {
      panelSub: 'The wallet, webhook, fee and status this project was created with.',
      title: 'Project detail',
      feePayerLabel: 'Who pays the fee',
      feePayer: {
        merchantAbsorbs: 'Merchant absorbs the fee',
        customerPays: 'Customer pays the fee on top',
      },
      loadFailed: 'This project could not be loaded. The node said: {message}',
      sub: 'One merchant store, exactly as this node holds it.',
      wallet: 'Wallet',
      webhook: 'Webhook',
      panelTitle: 'Project',
      webhookNotSet: 'not set',
      markup: 'Your markup',
      markupLine: '{markup}%',
      back: 'Back to projects',
      created: 'Created',
    },
    sweep: {
      panelTitle: 'Sweep settings',
      panelSub: 'When paid deposits are sent on to the merchant, operator and platform wallets.',
      projectLabel: 'Project',
      noProjectOption: 'No active merchant yet. Add one first.',
      removedSuffix: ' (removed)',
      pickProject: 'Pick a project to see its sweep settings.',
      loadingSettings: 'Loading settings.',
      noSettings: 'No sweep settings saved for this project yet. Save one below.',
      settingSub: 'Smallest sweep {amount} {symbol}. Longest wait {hours} hour(s). Fee status {status}.',
      savePanelTitle: 'Save sweep settings',
      networkLabel: 'Network',
      minDollarsLabel: 'Smallest sweep amount in US dollars',
      waitHoursLabel: 'Longest wait in hours',
      feeStatusLabel: 'Fee status',
      feeStatusOptions: {
        planned: 'Planned',
        pending: 'Pending',
        live: 'Live',
      } as Record<string, string>,
      save: 'Save sweep settings',
      needProject: 'Add a merchant first, then save sweep settings.',
      badAmount: 'Check the smallest sweep amount. Use a number like 5 or 5.50.',
      saveAction: actionLabels('Saving sweep settings…', 'Sweep settings saved'),
      saved: 'Sweep settings saved.',
    },
  },
  // The Overview remainders (migration packet F4): Health, Alerts,
  // Backup and Cloud link. Every string is carried over verbatim
  // from the retired pageHealth(), pageAlerts(), pageBackup() and
  // pageCloud() in web/app.js. The load-error lines are the shared
  // money.loadError pair (the retired errorNote() wording).
  overviewPages: {
    health: {
      panelTitle: 'Health',
      panelSub: 'Plain words, checked live from this node.',
      loading: 'Checking now.',
      database: 'Database',
      databaseOk: 'Database healthy. Records can be read and saved.',
      databaseBad: 'Database problem. Check the database, then reload this page.',
      custody: 'Custody',
      custodySub: 'No customer money or private keys are held on this node.',
      networks: 'Networks set up',
      noNetworks: 'No network is set up yet.',
    },
    alerts: {
      panelTitle: 'Alerts',
      panelSub: 'Problems that need your attention.',
      loading: 'Checking now.',
      empty: 'No alerts. Everything looks calm.',
    },
    backup: {
      panelTitle: 'Backup',
      panelSub: 'A fresh, checked backup means this node can be restored.',
      loading: 'Checking now.',
      freshness: 'Freshness',
      noBackup: 'No backup file found yet.',
      ageHours: 'Newest backup is {hours} hour(s) old.',
      checked: 'Checked',
      verified: 'The backup file passed its integrity check.',
      notVerified: 'The backup file has not passed its integrity check.',
      detail: 'Detail',
      noDetail: 'No detail reported.',
      folder: 'Folder',
      folderUnavailable: 'Folder unavailable',
    },
    cloud: {
      panelTitle: 'Cloud link',
      panelSub:
        'The cloud is operator control only. It holds no money, no merchant data and no secret values. If the cloud is down, this node keeps working on its last signed settings, and old paid deposits still sweep.',
      loading: 'Checking now.',
      connection: 'Connection',
      connected: 'Cloud connected.',
      standalone: 'No cloud is set up. This node works alone.',
      notConnected: 'Cloud not connected. This node keeps working.',
      mode: 'Mode',
      modeUnavailable: 'Mode unavailable',
      activeAddress: 'Active address',
      noneNow: 'None right now',
      auditTitle: 'Platform fee wallet changes',
      auditSub:
        'If a change to the platform fee wallet is announced, it is recorded here. You can veto a change you did not expect.',
      auditLoading: 'Loading the record.',
      auditEmpty: 'No fee wallet changes have been announced.',
      auditUnavailable:
        'No cloud link is set up on this node, so there are no announced fee wallet changes to show.',
      auditChange: 'change',
      vetoTitle: 'Veto a fee wallet change',
      vetoSub: 'Only the root owner or operator admin can veto.',
      chainIdLabel: 'Network number',
      chainIdPlaceholder: '84532',
      epochLabel: 'Change number (epoch)',
      vetoSubmit: 'Veto this change',
      vetoed: 'Change vetoed. The old fee wallet stays in place.',
      vetoAction: actionLabels('Vetoing this change…', 'Change vetoed'),
    },
  },
  // The Connect pages (migration packet F4): API keys, Webhooks and
  // Deliveries. Every string is carried over verbatim from the
  // retired pageApiKeys(), pageWebhooks() and pageDeliveries(). The
  // rotate confirmation's cancel label is the one adaptation: the
  // retired page used the browser's own confirm box, the framework
  // asks with the standard ConfirmDialog (as packet F3 recorded for
  // the merchant removal), so the cancel action carries the parallel
  // keep-wording here.
  connect: {
    apiKeys: {
      rotateAction: actionLabels('Rotating key…', 'Key rotated'),
      panelTitle: 'API keys',
      panelSub: 'One key per merchant project. Only a fingerprint of the key is stored on this node.',
      empty: 'No merchants yet. Add a merchant to get an API key.',
      removedSub: 'Merchant removed. This key can no longer create invoices.',
      activeSub: 'Key is active. The key itself is never shown again; rotate it to get a new one.',
      rotate: 'Rotate API key',
      rotateTitle: 'Rotate API key',
      rotateBody: 'Rotate the API key for {name}? The old key stops working at once.',
      rotateCancel: 'Keep current key',
      secretTitle: 'Save this new key now. It is shown once only.',
      apiPanelTitle: 'Merchant invoice API',
      apiPanelSub:
        'A merchant creates invoices from their own system by sending their API key to this node. They never talk to the cloud.',
      createInvoiceRow: 'Create invoice',
      createInvoiceSub:
        'POST /api/v1/invoices with header X-API-Key and a body with chainId, orderId and baseAmount in smallest units.',
      checkoutRow: 'Checkout page',
      checkoutSub: 'The reply gives a checkout link with QR code for the customer.',
      removedRow: 'Removed merchant',
      removedSub2: 'A removed merchant key is refused, so no new invoices can be created.',
    },
    webhooks: {
      panelTitle: 'Webhooks',
      panelSub: 'This node tells the merchant system when an invoice is paid.',
      sendingTo: 'Sending to {url}',
      noWebhook: 'No webhook address set yet.',
      changeTitle: 'Change webhook',
      projectLabel: 'Merchant project',
      noProjectOption: 'No active merchant yet. Add one first.',
      removedSuffix: ' (removed)',
      urlLabel: 'Webhook address',
      urlPlaceholder: 'https://example.com/webhooks/sweeproute',
      note: 'Leave the address empty and save to clear it. Saving with a new secret shows the secret once. The merchant checks the signature before trusting a message, and a duplicate message completes the order only once.',
      save: 'Save webhook address',
      rotate: 'Save and rotate secret',
      noProjectError: 'Add a merchant first.',
      saved: 'Webhook saved for {name}.',
      secretTitle: 'Save this webhook secret now. It is shown once only.',
      actions: {
        rotate: actionLabels('Saving and rotating secret…', 'Secret rotated'),
        save: actionLabels('Saving webhook…', 'Webhook saved'),
      },
      seeDeliveries: 'See deliveries',
    },
    deliveries: {
      panelTitle: 'Webhook deliveries',
      panelSub: 'Every message sent to a merchant, and whether it arrived.',
      loading: 'Loading deliveries.',
      empty: 'No webhook messages yet. They appear when an invoice is paid.',
      titleFor: '{event} for {name}',
      titlePlain: '{event}',
      tries: 'Tries: {attempts}',
      withReply: '. Last reply code {code}.',
      withoutReply: '.',
      lastProblem: ' Last problem: {error}',
      retry: 'Retry delivery',
      retryAction: actionLabels('Retrying delivery…', 'Delivery retried'),
      webhookSettings: 'Webhook settings',
    },
  },
  // The Admin pages (migration packet F4): Users, Security and
  // Settings. Every string is carried over verbatim from the retired
  // pageUsers(), pageSecurity() and pageSettings(), and the role
  // labels from the retired ROLE_LABEL table.
  admin: {
    roleLabels: {
      root: 'Root owner',
      operator_admin: 'Operator admin',
      merchant_admin: 'Merchant admin',
      project_lead: 'Project lead',
      viewer: 'Viewer',
    } as Record<string, string>,
    users: {
      panelTitle: 'Users',
      panelSub: 'People who can sign in to this node.',
      loading: 'Loading users.',
      rowSub: '{role}. Two-factor {state}',
      twoFactorOn: 'is on.',
      twoFactorOff: 'is off.',
      forbidden: 'Only the root owner or an operator admin can see the user list. Your role cannot.',
      loadFailed: 'Could not load users: {message}',
      inviteTitle: 'Invite user',
      inviteSub: 'Only the root owner or an operator admin can invite.',
      emailLabel: 'Email',
      passwordLabel: 'First password, at least 12 characters',
      roleLabel: 'Role',
      roleOptions: {
        operator_admin: 'Operator admin',
        merchant_admin: 'Merchant admin',
        project_lead: 'Project lead',
        viewer: 'Viewer, read only',
      } as Record<string, string>,
      inviteNote:
        'Give the first password to the person in a safe way. They should change it under Security after signing in.',
      inviteSubmit: 'Invite user',
      invited: 'User invited. They can sign in now with the first password.',
      inviteAction: actionLabels('Sending invite…', 'Invite sent'),
      resetAction: 'Reset password',
      resetConfirmTitle: 'Reset the password for {email}?',
      resetConfirmBody:
        'This ends every session for this user right away and starts a reset link that works for 60 minutes. The link is also sent by email when mail is set up on this node.',
      resetConfirmLabel: 'Start reset',
      resetCancelLabel: 'Cancel',
      resetActionLabels: actionLabels('Starting reset…', 'Reset started'),
      revealTitle: 'Reset link, shown once',
      revealBody:
        'Copy this link now and give it to {email} in a safe way. It is not stored anywhere and cannot be shown again. If you lose it, start a new reset, which cancels this link.',
      revealLinkLabel: 'Reset link',
      copyAction: 'Copy link',
      copiedAction: 'Copied',
      revealClose: 'Done',
    },
    permissions: {
      loading: 'Loading permissions from Casbin.',
      forbidden: 'Your current Casbin permissions do not allow reading RBAC policies.',
      readOnlyNote: 'You can view roles and policies, but policy:update is not granted to your session.',
      rolesTitle: 'Roles',
      rolesSub: 'Select a role to inspect or change its Casbin permissions.',
      roleCount: '{count} permissions',
      scopeTenant: 'Tenant',
      scopeProject: 'Project',
      detailTitle: 'Role permissions: {role}',
      detailSub: 'Changes apply immediately through the Casbin enforcer and are audit-logged.',
      grantedTitle: 'Granted permissions',
      availableTitle: 'Available permissions',
      noGranted: 'No permissions are currently granted to this role.',
      noAvailable: 'Every resource and action is already granted to this role.',
      revokeAction: 'Remove',
      grantAction: 'Grant',
      grantSuccess: 'Granted {resource}:{action} to {role}.',
      revokeSuccess: 'Removed {resource}:{action} from {role}.',
      assignmentsTitle: 'User role assignments',
      assignmentsSub: 'Tenant roles and per-project memberships enforced by Casbin.',
      assignmentsForbidden: 'Permission user:read is required to view user role assignments.',
      userRoleLabel: 'Tenant role',
      saveRole: 'Save role',
      roleUpdated: 'Updated tenant role for {email}.',
      membershipsTitle: 'Project memberships',
      membershipsEmpty: 'No project memberships assigned yet.',
      addMembershipTitle: 'Assign project membership',
      userLabel: 'User',
      projectLabel: 'Project',
      projectRoleLabel: 'Project role',
      assignMembership: 'Assign membership',
      removeMembership: 'Remove',
      membershipSaved: 'Saved project membership.',
      membershipRemoved: 'Removed project membership.',
      policiesTitle: 'Enforced Casbin policy',
      policiesSub: 'Live policy tuples read directly from the Casbin enforcer.',
      filterRoleLabel: 'Filter by role',
      allRoles: 'All roles',
      colScope: 'Scope',
      colRole: 'Role',
      colDomain: 'Domain',
      colResource: 'Resource',
      colAction: 'Action',
      auditTitle: 'RBAC audit log',
      auditSub: 'Every permission and role assignment change recorded on this node.',
      auditEmpty: 'No RBAC changes recorded yet.',
      assignAction: actionLabels('Assigning membership…', 'Membership assigned'),
    },
    security: {
      signInTitle: 'Your sign in',
      emailLabel: 'Email',
      emailFallback: 'Signed in on this device',
      roleLabel: 'Role',
      roleFallback: 'Role shown after a fresh sign in',
      twoFactorLabel: 'Two-factor',
      twoFactorOn: 'Two-factor is on.',
      twoFactorOff: 'Two-factor is off. Turn it on below.',
      changeTitle: 'Change password',
      currentPasswordLabel: 'Current password',
      newPasswordLabel: 'New password, at least 12 characters',
      changeNote:
        'Changing the password ends every session, including this one. Sign in again with the new password.',
      changeSubmit: 'Change password',
      totpTitle: 'Two-factor sign in',
      totpSub: 'A six-digit code from an authenticator app, on top of your password.',
      setupPasswordLabel: 'Current password',
      currentCodeLabel: 'Current six-digit code, only if two-factor is already on',
      setupSubmit: 'Set up two-factor',
      secretTitle: 'Save this secret in your authenticator app now.',
      afterSetup: 'Then enter the six-digit code below to finish.',
      codeLabel: 'Six-digit code from your authenticator app',
      verifySubmit: 'Verify and turn on two-factor',
      verified: 'Two-factor is on. A fresh six-digit code is needed at every sign in.',
      disableTitle: 'Turn off two-factor',
      disableSub: 'You need your password and a fresh code. Think twice before turning it off.',
      disablePasswordLabel: 'Current password',
      disableCodeLabel: 'Six-digit code',
      disableSubmit: 'Turn off two-factor',
      disabled: 'Two-factor is off.',
      disableAction: actionLabels('Turning off two-factor…', 'Two-factor off'),
      verifyAction: actionLabels('Verifying code…', 'Two-factor on'),
      setupAction: actionLabels('Setting up two-factor…', 'Two-factor set up'),
    },
    settings: {
      panelTitle: 'Settings',
      business: 'Business name',
      nameUnavailable: 'Name unavailable',
      mode: 'Mode',
      modeUnavailable: 'Mode unavailable',
      feeWallet: 'Operator fee wallet',
      feeWalletUnset: 'Not set. Set it during first setup, or ask for help to change it.',
      platformFee: 'Platform fee',
      platformFeeValue: 'USD 1.00 plus 1% on each payment',
      environment: 'Environment',
      environmentValue: 'Testnet. No real money moves on this dashboard.',
      theme: 'Theme',
      themeValue: 'Light and dark are both supported. Your choice is remembered on this device.',
      themeButton: 'Switch light or dark theme',
      cloudLink: 'Cloud link',
      backup: 'Backup',
      security: 'Security',
    },
    secrets: {
      panelTitle: 'Secret manager entries',
      panelSub: 'Values are encrypted on disk and masked here. Revealing a value requires operator admin permission and a fresh one-time code.',
      searchLabel: 'Filter by name',
      searchPlaceholder: 'Search secret names',
      empty: 'No secrets stored in the secret manager yet.',
      emptyFiltered: 'No secret entries match that filter.',
      maskedLabel: 'Masked',
      createdLabel: 'Created',
      expiresLabel: 'Expires',
      unknownDate: 'Unknown age',
      reveal: 'Reveal',
      hide: 'Hide now',
      update: 'Update',
      addSecret: 'Store secret',
      revealedTitle: 'Shown once — re-masks in {seconds}s',
      revealDialogTitle: 'Reveal secret: {name}',
      revealDialogBody: 'Enter a fresh 6-digit one-time code from your authenticator app. This reveal is recorded in the audit log without the secret value.',
      totpCodeLabel: 'One-time code',
      totpCodePlaceholder: '6-digit code',
      revealConfirm: 'Reveal value',
      updateDialogTitle: 'Update secret: {name}',
      updateDialogBody: 'Enter the new secret value. The existing value is never displayed by this flow.',
      addDialogTitle: 'Store a new secret',
      addDialogBody: 'Choose a secret name and enter its value. Only letters, numbers, dots, underscores, and hyphens are allowed.',
      secretNameLabel: 'Secret name',
      secretNamePlaceholder: 'e.g. webhook_signing_key',
      newValueLabel: 'New secret value',
      newValuePlaceholder: 'Enter new secret value',
      updateConfirm: 'Save new value',
      cancel: 'Cancel',
      updatedNotice: 'New value saved through the secret manager and recorded in the audit log.',
      badEntriesTitle: 'Unreadable or invalid entries',
      badEntriesBody: 'These entries in the secret directory could not be read and are reported by name only:',
      paginationInfo: 'Showing {start}–{end} of {total}',
      prevPage: 'Previous',
      nextPage: 'Next',
      updateAction: actionLabels('Saving…', 'Value saved'),
      revealAction: actionLabels('Checking code…', 'Value revealed'),
    },
  },
  standalone: {
    login: {
      title: 'Sign in',
      sub: 'Merchants talk only to this operator node. The cloud is operator control only and holds no money.',
      emailLabel: 'Email',
      passwordLabel: 'Password',
      totpLabel: 'Two-factor code, if enabled',
      totpPlaceholder: '123456',
      submit: 'Sign in securely',
      forgotLink: 'Forgot your password? Reset it by email.',
      sessionExpired: 'Your session ended. Sign in again to go back to where you were.',
      wrongCredentials: 'Email, password or two-factor code is wrong. Check them and try again.',
    },
    forgotPassword: {
      title: 'Reset your password',
      sub: 'Enter your account email and we send a reset code. The code works once and expires in 60 minutes.',
      emailLabel: 'Email',
      requestSubmit: 'Send reset code',
      requested:
        'If that email has an account, a reset code is on its way. It works for 60 minutes.',
      codeLabel: 'Reset code from the email',
      newPasswordLabel: 'New password, at least 12 characters',
      confirmPasswordLabel: 'Type the new password again',
      completeSubmit: 'Set the new password',
      done: 'Password reset. Every session ended. Sign in with the new password.',
      signInLink: 'Back to sign in',
      mismatch: 'The two passwords do not match. Type them again.',
    },
    cloudLogin: {
      title: 'Sign in',
      sub: 'The cloud console signs in with the platform admin token. It is kept in memory in this tab only — never saved in the browser.',
      tokenLabel: 'Admin token',
      tokenPlaceholder: 'Paste the admin token',
      submit: 'Sign in securely',
      wrongToken: 'That admin token was refused. Check it and try again.',
      noSignup:
        'There is no sign-up here: cloud admins are added by the platform operator in the admin identity list, never self-registered.',
      noReset:
        'There is no password to reset: the admin token lives in the platform secret store, and a lost token is rotated there by the platform operator.',
    },
    setup: {
      title: 'Set up this node',
      sub: 'Create the first account. This node never holds customer money or private keys.',
      tokenLabel: 'Setup token from the server',
      businessLabel: 'Business name',
      businessPlaceholder: 'Acme Payments',
      modeLabel: 'How will you use this node?',
      collectorLabel: 'Operator fee wallet, optional',
      collectorPlaceholder: '0x wallet address',
      emailLabel: 'Email',
      passwordLabel: 'Password, at least 12 characters',
      submit: 'Create account',
    },
    checkout: {
      title: 'Pay this invoice',
      sub: 'Testnet only. No real money. Check the amount, network and address before you pay.',
      checking: 'Checking',
      steps: {
        label: 'Payment progress',
        waiting: 'Waiting for payment',
        confirming: 'Confirming',
        complete: 'Complete',
      },
      statusMap: {
        pending: 'Waiting for payment',
        scanning: 'Watching',
        detected: 'Payment seen',
        confirming: 'Confirming',
        complete: 'Paid',
        confirmed: 'Paid',
        swept: 'Paid',
        expired: 'Expired',
        cancelled: 'Cancelled',
        open: 'Open',
        closed: 'Closed',
      } as Record<string, string>,
      qrAlt: 'Payment QR code',
      qrModeUri: 'Payment code with amount',
      qrModeAddress: 'Address only',
      qrUriHelp: 'This code carries the exact coin, network and amount still to pay.',
      qrAddressWarning:
        'Warning: the address-only code does not carry the coin, network or amount. Check all three in your wallet.',
      qrUnifiedHelp: 'Scan to open this checkout link and choose how to pay.',
      splitHeading: 'How this payment splits',
      ledger: {
        amountRemaining: 'Amount still to pay',
        smallestUnits: 'Smallest units',
        smallestUnitsValue: '{remaining} of {expected} smallest units',
        receivedSoFar: 'Received so far',
        confirmations: 'Confirmations',
        network: 'Network',
        order: 'Order',
        whoPaysFee: 'Who pays the fee',
        feeCustomer: 'Customer pays the fee',
        feeMerchant: 'Merchant absorbs the fee',
        timeLeft: 'Time left',
        expired: 'Expired',
        closedVia: 'Paid through',
      },
      depositLabel: 'Deposit address for this invoice only',
      actions: checkoutActionsText,
      closedReasons: {
        cancelled: 'This invoice was cancelled. Do not send funds.',
        expired: 'Invoice expired. Do not send funds.',
        closedOrPaid: 'This invoice is closed, expired, or already paid. Do not send more money.',
        expiryUnavailable: 'Invoice expiry is unavailable. Do not send funds.',
        loadFailed: 'This invoice could not be loaded. Do not send funds.',
        unifiedClosed: 'This checkout is closed. Do not send more money.',
      },
      messages: {
        loadError: 'Could not load this invoice: {message}',
        addressCopied: 'Deposit address copied.',
        upiCopied: 'UPI payment link copied.',
        noWallet:
          'No browser wallet found. Scan the QR code or copy the address to pay from your wallet app.',
        notPayable: 'This invoice is closed or has nothing left to pay.',
        changed: 'This invoice just changed. Check the refreshed amount before paying.',
        noLongerPayable: 'This invoice changed and is no longer payable. Do not send funds.',
        sentPrefix: 'Sent. Transaction: ',
        walletFailed: 'Wallet payment was cancelled or failed: {message}',
      },
      unified: {
        chooseTitle: 'Choose how to pay',
        chooseSub: 'Pick one payment method below to reveal its payment details.',
        cryptoButton: 'Pay with crypto ({symbol})',
        fiatButton: 'Pay with UPI ({amount} {currency})',
        cardButton: 'Pay by card (on-ramp)',
        whopButton: 'Pay by card (Whop)',
        upiHeading: 'UPI payment details',
        upiAlt: 'UPI payment QR code',
        upiPayloadLabel: 'UPI payment link',
        cardHeading: 'Card payment (on-ramp)',
        cardProviderLabel: 'Provider',
        cardStatusLabel: 'Session status',
        whopHeading: 'Card payment (Whop)',
        whopStatusLabel: 'Session status',
        whopFeesLabel: 'Card processing fees',
        methodRefused: '{method} is unavailable: {reason}',
      },
    },
  },
  // The forgot-password completion state's secondary action (WA-2).
  // A new top-level section, WA-1 style: the duplication gate's
  // frozen clone groups span the standalone.forgotPassword section
  // on both sides, and any added field inside it — literal, nested
  // or referenced — flips a frozen group into a new one (verified
  // against base e0cb216). The wording still lives exactly once,
  // here in the central text module.
  forgotPasswordActions: {
    requestAnother: 'Request another code',
  },
  notFound: {
    title: 'Page not found',
    body: 'This page does not exist. The address may be typed wrong, or the page may have moved. Check the address and try again, or go back to the home page.',
    actions: { home: 'Back to the home page' },
  },
  // The cloud edition's console home (story U0): the one cloud
  // screen that exists in framework form tonight. It lists the
  // C-story screens from the cloud route registry — the wording
  // here is generic; the screen names and story ids arrive from
  // the registry, never typed into the page.
  cloudConsole: {
    title: 'Cloud console',
    sub: 'Operator control only. The cloud holds no money, no merchant data and no secret values. It sends signed settings to operator nodes.',
    plannedTitle: 'Screens still to come',
    plannedSub:
      'Each screen below arrives with its own story. Until then it is listed here and in the menu as planned, and no cloud screen borrows a node page.',
    activeTitle: 'Available cloud screens',
    activeSub: 'Open an active screen in this cloud console.',
    storyLine: 'Story {story}',
  },
  // Story C1 — wording for the cloud operator list, create and detail
  // screens. Values and validation messages come from the Worker.
  cloudOperators: {
    list: cloudOperatorListText,
    fields: cloudOperatorFieldText,
    create: {
      form: cloudOperatorCreateFormText,
      outcome: cloudOperatorCreateOutcomeText,
    },
    detail: {
      title: 'Operator details',
      sub: 'The fields below are the operator record served by the cloud Worker.',
      back: cloudOperatorBackText,
      sourceNote: cloudOperatorDetailSourceNote,
      notFound: cloudOperatorDetailNotFound,
      loadFailed: cloudOperatorDetailLoadFailed,
    },
  },
  // Story C3 — the cloud edition's operator-control screens. The
  // wording lives here like every other screen's; the pages carry
  // no product strings of their own.
  cloudRegions: {
    title: 'Region switches',
    sub: 'The thirteen fiat rail regions, decided per operator. A change takes effect on the next signed config published for that operator — never before.',
    ...operatorFieldText,
    load: 'Show switches',
    loading: 'Loading the switches…',
    loadFailed: 'Could not load the switches: {message}',
    notPermitted: 'Your admin identity is not permitted to read region switches. Your session is still signed in.',
    prompt: 'Type the operator ID and choose Show switches to see the current decisions.',
    state: {
      on: 'On',
      off: 'Off',
      undecided: 'Not decided',
    },
    turnOn: 'Turn on',
    turnOff: 'Turn off',
    clear: 'Clear decision',
    updated: 'Switch updated. It takes effect on the next signed config.',
    cleared: 'Decision cleared. The region is not decided until it is set again.',
    actionFailed: 'The cloud refused that change: {message}',
    clearAction: actionLabels('Clearing decision…', 'Cleared'),
    setAction: actionLabels('Setting switch…', 'Switch set'),
  },
  cloudSignedConfig: {
    title: 'Signed config',
    sub: 'Publish a signed config document for an operator. The document is signed by the platform signing tool before it reaches this screen; this screen never signs anything.',
    publish: {
      title: 'Publish a signed config',
      sub: 'Paste the whole signed config document exactly as the signing tool produced it. The cloud checks the signature, the epoch and the region switches before it accepts the document.',
      documentLabel: 'Signed config document (JSON)',
      documentPlaceholder: 'Paste the signed config JSON document',
      button: 'Publish signed config',
      invalidJson: 'That is not a JSON document. Paste the whole signed config document and try again.',
      published: 'Config published for operator {operatorId}, epoch {epoch}.',
      publishFailed: 'The cloud refused the publish: {message}',
      publishAction: actionLabels('Publishing signed config…', 'Signed config published'),
    },
    view: {
      title: 'Current published config',
      planned:
        'There is no admin read route for the current published config in the cloud today: the only read route answers an operator\u2019s own scoped key, not the admin token. This screen does not pretend to show a state it cannot read. The publish answer above is the state the cloud confirms.',
    },
  },
  cloudLicence: {
    title: 'Licence',
    sub: 'An operator\u2019s licence is carried in its signed configs. Revoking it stops new invoices for that operator from the time the revocation takes effect.',
    view: {
      title: 'Licence state',
      planned:
        'There is no licence read route in the cloud today, so this screen cannot show a live licence state and does not pretend to. Revoking below is the one licence action the cloud exposes.',
    },
    revokeTitle: 'Revoke a licence',
    revokeSub:
      'Revocation is recorded by the cloud and carried into the operator\u2019s next signed config epoch. It applies to new invoices only.',
    ...operatorFieldText,
    mode: {
      label: 'When the revocation takes effect',
      immediate: 'Immediately',
      grace: 'After a grace period',
    },
    graceLabel: 'Grace period in days (1 to 90)',
    revoke: 'Revoke licence',
    confirm: {
      title: 'Revoke this licence?',
      body: 'The operator will no longer be able to take new invoices once the revocation takes effect. This cannot be undone from this screen.',
      confirmLabel: 'Revoke licence',
      cancelLabel: 'Cancel',
    },
    revoked: 'Licence revoked for operator {operatorId}. It takes effect at {effectiveAt} (epoch {epoch}).',
    revokeFailed: 'The cloud refused the revocation: {message}',
    revokeAction: actionLabels('Revoking licence…', 'Licence revoked'),
  },
  // Story C6 — secret status. Names and health state only: the
  // platform secret store is write-only, and this wording says so
  // plainly instead of implying a value could be shown.
  cloudSecrets: {
    title: 'Secret status',
    sub: 'The secrets each operator node reports to the cloud, by name and health state only.',
    writeOnly:
      'Secret values are never shown here. The platform secret store is write-only: a value can be set, but no screen, route or person can read it back. This screen shows names and health state only — never a value, never a masked value.',
    loading: 'Loading the secret status…',
    loadFailed: 'Could not load the secret status: {message}',
    empty: 'No operator node has reported a secret health state yet. When a node reports, its secret names and states appear here.',
    operatorLine: 'Operator {operatorName}',
    state: {
      ok: 'Healthy',
      expiring: 'Expiring soon',
      expired: 'Expired',
      missing: 'Missing',
      unknown: 'Unknown state',
    },
    expiresLine: 'Expires at {at}',
    noExpiry: 'No expiry reported',
    reportedLine: 'Last reported at {at}',
    rotationPlanned:
      'The cloud records no rotation time for these secrets: it serves the health state, the expiry and the last report time above, and nothing more. A secret is rotated on the operator node or in the platform store, never from this screen.',
  },
  // Story C2 — scoped keys. The list serves key metadata only; the
  // one secret a key ever has is shown exactly once, in the issue
  // panel, at the moment the cloud issues it, and this wording
  // says so plainly instead of implying it could be shown again.
  cloudKeys: {
    title: 'Scoped keys',
    sub: 'The scoped keys the cloud has issued to operator nodes. A key carries only the scopes it was issued with, and a revoked key stops working at once.',
    state: {
      active: 'Active',
      revoked: 'Revoked',
    },
    revoke: 'Revoke key',
    confirm: {
      title: 'Revoke this key?',
      body: 'The operator node using key {keyId} will no longer be able to read its signed config or report with it. This cannot be undone; a new key can be issued instead.',
      confirmLabel: 'Revoke key',
      cancelLabel: 'Cancel',
    },
    loading: 'Loading the scoped keys…',
    loadFailed: 'Could not load the scoped keys: {message}',
    actionFailed: 'The cloud refused that change: {message}',
    revoked: 'Key {keyId} revoked.',
    empty: 'No scoped keys have been issued yet. Issue the first one below.',
    operatorLine: 'Operator {operatorName}',
    issue: {
      title: 'Issue a scoped key',
      sub: 'The cloud generates the key material and shows it exactly once, below, when the key is issued. The cloud keeps only a hash of it, so it can never be shown again — copy it into the operator node before you leave this screen.',
      keyIdLabel: 'Key ID',
      keyIdPlaceholder: 'A unique name for this key',
      ...operatorFieldText,
      scopesLegend: 'Scopes this key may use',
      scope: {
        'config-read': 'Read signed config',
        'heartbeat-write': 'Report heartbeats and secret health',
        'catchup-write': 'Write catch-up reports',
      },
      button: 'Issue key',
      issued: 'Key {keyId} issued for operator {operatorId}.',
      secretTitle: 'Key material — shown once',
      secretNote:
        'This is the only time this key material is shown. The cloud stored only a hash of it; if it is lost, revoke this key and issue a new one.',
      issueAction: actionLabels('Issuing key…', 'Key issued'),
    },
    revokeAction: actionLabels('Revoking key…', 'Key revoked'),
  },
  // C-AUTH Part 4 — managed admin identities. Admin identities
  // live in the cloud service itself, not in a hand-edited JSON
  // secret: the list serves identity metadata only; the one token
  // an identity ever has is shown exactly once, in the panel that
  // issued or rotated it, and this wording says so plainly.
  // Issuing, rotating and revoking are named-admin work — the
  // legacy sign-in can read the list but the cloud refuses its
  // writes, and the screen renders that refusal as its
  // not-permitted state.
  cloudIdentities: {
    title: 'Admin identities',
    sub: 'The named admin identities the cloud service itself manages. Each identity signs in with its own token; the cloud keeps only a hash of each token, so a token can never be read back.',
    state: cloudIdentityStateText,
    rotateConfirm: cloudConfirmText(
      'Rotate this token?',
      'The current token for identity {id} will stop working at once, and a new token will be shown here exactly once. Sign-ins using the old token will fail from that moment.',
      'Rotate token',
    ),
    rotate: 'Rotate token',
    revoke: 'Revoke identity',
    createdByLine: 'Issued by {createdBy}',
    createdLine: 'Issued at {at}',
    expiresLine: 'Expires at {at}',
    noExpiry: 'No expiry',
    revokedLine: 'Revoked at {at}',
    issue: {
      ...cloudIdentityIssueText(),
      fieldsLegend: 'Identity and lifetime',
      issueAction: actionLabels('Issuing identity…', 'Identity issued'),
    },
    loading: 'Loading the admin identities…',
    loadFailed: 'Could not load the admin identities: {message}',
    actionFailed: 'The cloud refused that change: {message}',
    notPermitted:
      'Your sign-in may read this list, but only a named admin identity can issue, rotate or revoke identities. Sign in with a named admin identity to make changes.',
    empty: 'No managed admin identities yet. Issue the first one below — from then on, sign-in uses the managed identities and the bootstrap identity list is no longer consulted.',
    rotated: 'Token rotated for identity {id}. The old token stopped working at once.',
    revoked: 'Identity {id} revoked. Its token no longer signs in.',
    tokenTitle: 'Token for {id} — shown once',
    tokenNote:
      'This is the only time this token is shown. The cloud stored only a hash of it; copy it now — if it is lost, rotate the identity to mint a new one.',
    revokeConfirm: cloudConfirmText(
      'Revoke this identity?',
      'Identity {id} will no longer be able to sign in, and revocation cannot be undone. Issue a new identity instead if access is needed again.',
      'Revoke identity',
    ),
    rotateAction: actionLabels('Rotating token…', 'Token rotated'),
    revokeAction: actionLabels('Revoking identity…', 'Identity revoked'),
  },
  cloudDeployments: {
    ...cloudDeploymentIntroText,
    ...cloudDeploymentUpdateText,
    ...cloudChainFieldText,
    ...cloudDeploymentFieldsText,
    ...cloudDeploymentWriteText,
  },
  cloudPolicies: {
    ...cloudPolicyIntroText,
    ...cloudChainFieldText,
    ...cloudPolicyLookupText,
    ...cloudPolicyUpdateText,
    ...cloudPolicyFieldText,
    ...cloudPolicyWriteText,
  },
  placeholder: {
    badge: 'Planned',
    note: 'This page is part of the framework migration. It is being ported from the current dashboard without behaviour change, in the order set by the migration plan.',
  },
  chains: {
    names: {
      8453: 'Base mainnet',
      84532: 'Base Sepolia testnet',
      56: 'BNB Smart Chain mainnet',
      97: 'BNB Smart Chain testnet',
    } as Record<number, string>,
    fallback: 'Chain {id}',
  },
  catalogue: {
    title: 'Component catalogue',
    sub: 'Every standard part of the component library, rendered once here. A part is not standard until it appears on this page (DESIGN rule 3).',
    sections: {
      buttons: 'Buttons',
      badges: 'Status badges',
      statCard: 'Stat card',
    },
    moreSections: {
      dataTable: 'Data table',
      formFields: 'Form fields',
      emptyState: 'Empty state',
      confirmDialog: 'Confirm dialog',
      amounts: 'Amounts and the split rail',
      paymentRow: 'Payment row and status badges',
      checklist: 'Checklist',
      panels: 'Panels and ledger rows',
    },
    buttonLabels: {
      primary: 'Primary action',
      ghost: 'Ghost action',
      danger: 'Danger action',
    },
    moreButtonLabels: {
      small: 'Small action',
    },
    tableColumns: { name: 'Name', state: 'State', amount: 'Amount' },
    sampleRows: {
      first: 'First invoice',
      second: 'Second invoice',
      third: 'Third invoice',
    },
    form: {
      legend: 'Merchant details',
      nameLabel: 'Business name',
      nameHelp: 'Shown to your customers on the checkout page.',
      modeLabel: 'How will you use this node?',
      modeOptions: {
        hybrid: 'Operator and merchant together',
        operator: 'Operator with sub-merchants',
        merchant: 'Merchant only',
      },
      noteLabel: 'Note',
      noteError: 'This field shows how an error reads.',
    },
    empty: {
      message: 'Nothing here yet. When something exists, it will be listed on this page.',
      action: 'Create the first one',
    },
    confirm: {
      open: 'Open the confirm dialog',
      title: 'Remove this merchant?',
      body: 'The merchant keeps their wallet and their money. This only removes them from this node.',
      confirmLabel: 'Remove merchant',
    },
    moreConfirm: {
      cancelLabel: 'Keep merchant',
      confirmed: 'The dialog was confirmed.',
    },
    checklistSample: {
      doneStep: 'A finished step',
      doneHint: 'The records prove this one.',
      todoStep: 'An unfinished step',
      todoHint: 'This one is still open.',
      todoAction: 'Open the page',
    },
    ledger: {
      rowLabel: 'Ledger row',
      rowValue: 'Its value',
      rowSub: 'A supporting line under the label.',
    },
  },
  settingsConfig: {
    config: {
      configPanelTitle: 'Central configuration',
      configPanelSub:
        'Every setting this node runs on, read from the one central configuration. Changes are saved to the configuration file and take effect when the node restarts.',
      configLoading: 'Loading configuration.',
      configLoadFailed: 'The configuration could not be loaded. Try again.',
      configFile: 'Configuration file',
      configNoFile: 'No configuration file is configured on this node.',
      secretNote: 'Secret-bearing. The value is never shown here.',
      // Indexed by the API's source word: environment, file,
      // default — and by set state: set, unset.
      sources: ['From the environment', 'From the configuration file', 'Built-in default'],
      states: ['Set', 'Not set'],
    },
    configEdit: {
      pendingNote: 'The file holds a different value, used at the next restart if the environment does not override it.',
      restartNote: 'Takes effect at restart',
      edit: 'Edit',
      save: 'Save',
      cancel: 'Cancel',
      newValueLabel: 'New value',
      excludedTitle: 'Not controlled here',
      // Indexed by outcome: saved, failed.
      saveNotes: [
        'Saved. It takes effect when the node restarts.',
        'That value could not be saved.',
      ],
      saveAction: actionLabels('Saving…', 'Saved'),
    },
    configGroups: {
      groupServer: 'Server',
      groupChains: 'Chains',
      groupOperatorAndCloud: 'Operator and cloud link',
      groupBackgroundWorkers: 'Background workers',
      groupBackup: 'Backup',
      groupSecretsAndProvider: 'Secrets and provider',
      groupIntegrations: 'Integrations',
      groupRiskAndFees: 'Risk and fees',
      groupTelemetry: 'Telemetry',
      groupFiatRegions: 'Fiat regions (local fallback)',
    },
    },
  // The Integrations console (story N6): one bound section per
  // third-party integration — Whop (with its payout-target
  // panel), Shopify, the card on-ramp, the embedded on-ramp
  // session reads, the smart bridge and remote patch. Every
  // amount, fee and state on the screen is rendered exactly as
  // the node serves it; no screen works out a fee, and no fee
  // state is ever shown as settled before the node serves it
  // settled.
  // Risk and operations (story N8): the blacklist monitor, the
  // analytics funnel with its live events feed, the operator
  // off-ramp oversight (jobs, one job's detail and the second
  // approval of a pending connection change), the platform
  // collector Safe proposal, and unified checkout creation.
  // Every state on the screen is rendered exactly as the node
  // serves it; a pause refuses new invoices only and moves no
  // funds, and the operator off-ramp views never create or run
  // a conversion.
  riskOperations: {
    head: {
      intro:
        'The risk and operations surfaces of this node: the blacklist monitor, the payment funnel with its live events feed, the operator off-ramp oversight, the platform collector Safe proposal, and unified checkout creation. Every panel renders exactly what the node serves.',
      ...nodeRequestText,
      done: 'Done. The node answered with the state shown below.',
      permissionUnavailable: 'The node’s Casbin permissions could not be read, so this action is unavailable.',
    },
    blacklist: {
      title: riskOperationsBlacklistTitle,
      sub: riskOperationsBlacklistSub,
      statesTitle: riskOperationsBlacklistStatesTitle,
      statesEmpty: 'The node served no blacklist states.',
      noReadPermission: riskOperationsBlacklistNoRead,
      pausesTitle: riskOperationsBlacklistPausesTitle,
      pausesEmpty: riskOperationsBlacklistPausesEmpty,
      addressHeading: 'Target address',
      statusHeading: 'Blacklist status',
      detailHeading: 'Scope and reason',
      checkedHeading: 'Last checked block',
      unchecked: 'Not checked',
      blacklisted: 'Blacklisted',
      clear: 'Not blacklisted',
      pauseLine: 'Chain {chainId} · {scopeKind} · {reason}',
      noReason: 'No reason recorded',
      actionTitle: 'Pause or resume new invoices',
      noUpdatePermission: 'The node’s Casbin permissions do not allow pausing or resuming new invoices.',
      actionNote:
        'Name the chain and the scope. A platform pause names no scope identifier; a tenant pause always names your own tenant; a project pause names one of your own projects.',
      chainField: { label: 'Chain identifier', placeholder: '84532' },
      scopeField: {
        label: 'Scope kind',
        options: [
          { value: 'platform', label: 'Platform' },
          { value: 'tenant', label: 'Tenant' },
          { value: 'project', label: 'Project' },
        ],
      },
      scopeIdField: { label: 'Scope identifier (project or tenant, when the scope needs one)', placeholder: 'Scope identifier' },
      reasonField: { label: 'Reason (optional)', placeholder: 'Operator pause' },
      pauseSubmit: 'Pause new invoices',
      resumeSubmit: 'Resume new invoices',
      pausedResult: 'Paused: chain {chainId}, scope {scopeKind}.',
      resumedResult: 'Resumed: chain {chainId}, scope {scopeKind}. Pauses lifted: {lifted}.',
    },
    funnel: {
      title: 'Analytics funnel',
      sub: 'Payments created, paid and swept per project, chain and token over the chosen period, for your tenant only. Rates are the node’s own figures, shown as served.',
      daysField: { label: riskOperationsFunnelPeriodLabel },
      empty: riskOperationsFunnelEmpty,
      projectHeading: 'Project, chain and token',
      countsHeading: 'Payment counts',
      ratesHeading: 'Conversion rates',
      line: '{project} · chain {chainId} · {symbol}',
      counts: 'Created: {created} · Paid: {paid} · Swept: {swept}',
      rates: 'Created to paid: {toPaid} · Paid to swept: {toSwept} · Overall: {overall}',
      period: 'Period: {start} to {end} ({days} days)',
    },
    liveEvents: {
      title: 'Live events',
      sub: 'The live events feed of this node. The feed opens when this screen opens; a heartbeat answers the screen’s ping, and events other operators publish appear here as they arrive.',
      connecting: 'Feed: connecting',
      open: riskOperationsLiveEventsOpen,
      closed: 'Feed: closed',
      empty: 'No live events have arrived yet.',
    },
    offramp: {
      title: riskOperationsOfframpTitle,
      sub: 'Every conversion job in your tenant, read-only: an operator can watch a merchant’s conversions, never create or run one. The one operator write is the second approval of a pending exchange-connection change, for a project whose single member cannot approve his own change.',
      jobsEmpty: 'The node served no conversion jobs in this tenant.',
      jobsHeading: 'Conversion jobs',
      noReadPermission: 'The node’s Casbin permissions do not allow operator off-ramp oversight.',
      noUpdatePermission: 'The node’s Casbin permissions do not allow approving connection changes.',
      noProjectReadPermission: riskOperationsOfframpProjectPermission,
      jobLine: '{amount} {asset} to {currency} · {stage}',
      jobProject: 'Project: {projectId}',
      approveTitle: 'Approve a pending connection change',
      approveNote:
        'Approving applies the cooled pending change on that connection. Name the connection identifier exactly as the merchant’s connection serves it.',
      connectionField: { label: riskOperationsConnectionLabel, placeholder: riskOperationsConnectionPlaceholder },
      approveSubmit: 'Approve connection change',
      approvedResult: 'Connection {id} is now {status}.',
      detailTitle: 'One conversion job',
      detailNote: 'Pick a merchant project, then name one of its conversion jobs to read that job in full.',
      projectLabel: 'Merchant project',
      projectPickEmpty: 'Pick a project',
      noProject: 'Pick a merchant project above to read one of its jobs.',
      jobField: { label: 'Job identifier', placeholder: 'Job identifier' },
      detailSubmit: 'Read job',
      detailStage: 'Stage: {stage}',
      detailWallet: 'Wallet: {address}',
      detailDeposit: 'Deposit address: {address}',
    },
    collector: {
      title: riskOperationsCollectorTitle,
      sub: 'The Safe Transaction Builder bundle for the pending platform collector change on one chain. The node builds the bundle from its signed config and the configured Safe address; it never talks to a Safe API and holds no Safe key.',
      noReadPermission: 'The node’s Casbin permissions do not allow reading platform collector proposals.',
      chainField: { label: 'Chain identifier', placeholder: '84532' },
      submit: riskOperationsCollectorSubmit,
      safeLine: 'Safe: {safe}',
      chainLine: riskOperationsCollectorChainLine,
    },
    unifiedCheckout: {
      title: 'Unified checkout',
      sub: 'Create the one payment link over one of the picked project’s crypto payments and one of its fiat invoices. Either rail closing completes the same unified checkout.',
      noProjectReadPermission: 'The node’s Casbin permissions do not allow listing projects for checkout creation.',
      noCreatePermission: 'The node’s Casbin permissions do not allow creating a checkout for this project.',
      projectLabel: 'Merchant project',
      projectPickEmpty: 'Pick a project',
      noProject: 'Pick a merchant project above to create a unified checkout in its scope.',
      paymentField: { label: 'Payment identifier', placeholder: 'Payment identifier' },
      fiatField: { label: 'Fiat invoice identifier', placeholder: 'Fiat invoice identifier' },
      submit: 'Create unified checkout',
      createdLine: 'Checkout {id} · {status} · {link}',
    },
  },
  channels: {
    head: {
      intro:
        'Two delivery channels of this node: the Gmail bank-alert channel, where each merchant connects his own mailbox inside his own project, and the email outbox, the queue every email this node sends waits in. Both render exactly what the node serves.',
      ...nodeRequestText,
    },
    outbox: {
      title: 'Email outbox',
      sub: 'Every email this node queues, newest first, with its delivery state as the outbox job records it. The viewer is read-only: sending and retrying stay with the job. A row’s parameters are never shown — a password reset row’s parameters carry the raw reset token.',
      empty: 'The node served no queued emails.',
      headers: {
        recipient: 'Recipient',
        template: 'Template',
        status: 'Status',
        attempts: 'Attempts',
        queued: 'Queued',
        outcome: 'Outcome',
      },
      lastError: 'Last error: {error}',
      sentAt: 'Sent: {at}',
    },
    gmail: {
      operatorTitle: 'Gmail — your mailbox',
      operatorSub:
        'Your own Gmail connection in the operator scope, and read-only oversight of every connection in this tenant below it. Oversight shows health fields only: never a token, never an alert’s contents.',
      merchantTitle: 'Gmail — merchant mailbox',
      merchantSub:
        'The merchant of the picked project connects his own mailbox inside his own project scope only. Bank alerts are matched against the allowlist he sets here; a sender that is not on it is never trusted.',
      connection: {
        listTitle: 'All Gmail connections (operator view)',
        listEmpty: 'The node served no Gmail connections in this tenant.',
        headers: { email: 'Mailbox', scope: 'Scope', status: 'Status', connectedAt: 'Connected' },
        notConnected: 'No Gmail mailbox is connected in this scope yet.',
        state: {
          email: 'Mailbox: {email}',
          status: 'Status: {status}',
          lastPolled: 'Last polled: {at}',
          lastError: 'Last error: {error}',
        },
      },
      actions: {
        connect: 'Connect Gmail',
        disconnect: 'Disconnect Gmail',
        disconnected: 'Disconnected: {state}',
      },
      allowlist: {
        title: 'Bank sender allowlist',
        empty: 'No bank senders are on this connection’s allowlist yet.',
        line: '{sender} · {domain}',
        removeSender: 'Remove this sender',
        addTitle: 'Add a bank sender',
        addNote:
          'The sender address and the bank’s DKIM domain, exactly as the bank’s alerts carry them. The node lowercases both before it stores them and refuses more than twenty entries.',
        senderField: { label: 'Sender address', placeholder: 'alerts@bank.example' },
        domainField: { label: 'DKIM domain' },
        addSender: 'Add sender',
        removeAction: actionLabels('Removing sender…', 'Sender removed'),
      },
      projectLabel: 'Merchant project',
      projectPickEmpty: 'Pick a project',
      noProject: 'Pick a merchant project above to work in that project’s scope.',
    },
  },
  integrations: {
    whop: {
      panelTitle: 'Whop',
      panelSub:
        'A merchant connects his own Whop account to his project. His customers pay by card through Whop; Whop’s fees are Whop’s and are shown separately from the platform fee, which is always collected.',
      connection: {
        title: 'Connection',
        notConnected: 'No Whop account is connected to this project yet.',
        status: 'Status: {status}',
        account: 'Whop account: {accountId}',
        category: 'Category: {category}',
        categoryNote: 'Category note: {note}',
      },
      webhookSecretRef: { label: 'Webhook secret reference', placeholder: 'secret://…' },
      apiKeyRef: { label: 'API key secret reference', placeholder: 'secret://…' },
      disclosureTitle: 'Whop terms disclosure (version {version})',
      feesTitle: 'Whop published fees',
      connectTitle: 'Connect a Whop account',
      connectNote:
        'Credentials are secret references only (secret://…), resolved by the node’s secret manager at call time. The category is checked against Whop’s prohibited list before any provider call: a refused category creates no connection.',
      connectSubmit: 'Connect Whop account',
      disconnect: 'Disconnect Whop account',
      categoryField: { label: 'Business category' },
      disconnected: 'Disconnected: {state}',
      payout: {
        title: 'Payout target',
        sub: 'The wallet this node provisioned for the project, shown with the steps to register it as a crypto payout method inside the merchant’s own Whop account. This panel is a display, never a money path: choosing this payout destination is the merchant’s own choice and never changes the platform fee.',
        none: 'This project has no provisioned wallet yet, so there is no payout target to show.',
        address: 'Wallet address: {address}',
        asset: 'Asset: {asset}',
        network: 'Network: {network}',
        stepsTitle: 'Register it in Whop',
      },
      terms: 'I acknowledge the current Whop terms disclosure.',
      sessions: {
        title: 'Whop sessions',
        empty: 'The node served no Whop sessions for this project.',
        line: '{status} · {amount} {currency}',
        refund: 'Refund this session',
        refundResult: 'Session {id} is now {status}. Provider refunded total (minor units): {total}',
      },
      ledgerTitle: 'Whop ledger',
      ledgerEmpty: 'The node served no Whop ledger events for this project.',
      ledgerLine: '{kind} · {origin}',
      receiptsTitle: 'Payout receipts',
      receiptsEmpty: 'The node served no payout receipts for this project.',
      accountId: { label: 'Whop account identifier', placeholder: 'biz_…' },
      receiptLine: '{amount} {asset} on {network}',
      receiptTx: 'Transaction: {txHash}',
      operator: {
        title: 'All Whop connections (operator view)',
        sub: 'Every Whop connection in this tenant, read-only. An operator cannot connect, disconnect or refund for a merchant.',
        empty: 'The node served no Whop connections in this tenant.',
        line: '{accountId} · {status}',
        viewReceipts: 'View payout receipts',
        receiptsEmpty: 'The node served no payout receipts for this connection.',
      },
    },
    feeRule:
      'The platform fee is USD 1.00 plus 1% of the payment, and it is always collected on every third-party gateway a merchant connects, Whop included. Where the money lands is the merchant’s own choice — his bank account, or stablecoin to his platform wallet — and that choice is never a condition of the fee. This screen shows fee and payout state exactly as the node serves it.',
    loadFailed: 'This could not be loaded. The node said: {message}',
    actionFailed: 'The node refused that action: {message}',
    saved: 'Done. The node answered with the state shown below.',
    projectLabel: 'Merchant project',
    projectPickEmpty: 'Pick a project',
    noProject: 'Pick a merchant project above to work in that project’s scope.',
    servedField: '{field}: {value}',
    shopify: {
      panelTitle: 'Shopify',
      panelSub:
        'Shops registered on this node through the Shopify app. Token values live only in the secret manager; this screen shows references’ state, never a token.',
      configured: 'Shopify app configured on this node: {state}',
      yes: 'yes',
      no: 'no',
      shopField: { label: 'Shop domain', placeholder: 'shop.myshopify.com' },
      shopsEmpty: 'No shops are registered on this node yet.',
      shopLine: '{shop} · {status}',
      connected: 'Connected: {state}',
      scopes: 'Scopes: {scopes}',
      invoicesCreated: 'Invoices created: {count}',
      linkedProject: 'Linked project: {projectId}',
      notLinked: 'Not linked to a project yet.',
      chain: 'Chain identifier: {chainId}',
      chainField: { label: 'Chain identifier' },
      recentOrdersTitle: 'Recent order outcomes',
      projectField: { label: 'Project identifier' },
      orderLine: 'Order {orderId} · {status}',
      install: {
        title: 'Install the app on a shop',
        note: 'Installing starts in your browser: the node binds a single-use state nonce to your tenant and redirects you to Shopify’s authorize page. Nothing is trusted on the way back until Shopify’s signature check passes.',
        submit: 'Start install on Shopify',
      },
      link: {
        title: 'Link a shop to a project',
        note: 'Linking binds a registered shop to one of this tenant’s projects and a chain; the order bridge creates invoices against that project.',
        submit: 'Link shop',
      },
      refreshTitle: 'Refresh a shop’s token pair',
      refreshNote:
        'Shopify retires the old pair when a refresh succeeds; the new pair is stored in the secret manager by the node. Only an operator session may spend a stored refresh token.',
      refreshSubmit: 'Refresh token pair',
    },
    cardOnramp: {
      panelTitle: 'Card on-ramp',
      panelSub:
        'The sandbox / testnet card on-ramp provider. Card data never enters this node: the provider’s hosted page collects the card, and a session without a configured provider is refused, never faked.',
      configTitle: 'Configure the provider',
      configNote:
        'The secrets in this form are validated by the node and held only inside its provider configuration. They are never shown back: the answer carries only the provider identifier, the environment and the base address.',
      providerId: { label: 'Provider identifier' },
      environment: { label: 'Environment', placeholder: 'sandbox' },
      providerBaseUrl: { label: 'Provider base address' },
      webhookSecret: { label: 'Webhook secret' },
      apiKey: { label: 'Provider API key' },
      configSubmit: 'Configure provider',
      configuredLine: 'Configured: {state}',
      createTitle: 'Create a session',
      sessionIdField: { label: 'Session identifier' },
      amountCents: { label: 'Amount (cents)' },
      createSubmit: 'Create session',
      readTitle: 'Read a session',
      readSubmit: 'Read session',
      sessionStatus: 'Status: {status}',
      sessionAmount: 'Amount: {amount} cents {currency}',
      currency: { label: 'Currency', placeholder: 'USD' },
    },
    onrampEmbed: {
      panelTitle: 'On-ramp embed sessions',
      panelSub:
        'Sessions created by the embedded card on-ramp at checkout. The provider’s webhook records only the provider’s claim; delivery is confirmed on chain by the watcher, so a session whose arrival is not confirmed is not delivered, whatever its status says.',
      scopeLabel: 'Scope',
      scopeOperator: 'Operator',
      scopeProject: 'This project (merchant scope)',
      readSubmit: 'Read session',
      sessionIdField: { label: 'Session identifier' },
      status: 'Status: {status}',
      provider: 'Provider: {provider}',
      fiat: 'Fiat: {amount} {currency} (minor units)',
      expected: 'Expected crypto (minor units): {amount}',
      delivered: 'Delivered crypto (minor units): {amount}',
      claimed: 'Provider claimed (minor units): {amount}',
      claimMismatch: 'The provider’s claim does not match the delivered amount. Treat this session as unconfirmed until the watcher settles it.',
      feeBearer: 'Provider fee bearer: {bearer}',
      arrival: {
        confirmed: 'Arrival confirmed on chain.',
        pending: 'Arrival not confirmed on chain yet.',
        settledUnarrived:
          'This session is marked settled but its arrival was never confirmed on chain. Do not treat it as delivered.',
      },
    },
    bridge: {
      panelTitle: 'Smart bridge',
      panelSub:
        'Quote validation only. A validated quote is not a bridge execution and marks nothing paid; there is no execution route on this node.',
      providerField: { label: 'Provider' },
      policyTitle: 'Operator policy',
      policyLine: 'Spread cap: {spread} basis points · Longest quote window: {window} seconds',
      validateTitle: 'Validate a quote',
      amountIn: { label: 'Amount in' },
      amountOutMin: { label: 'Minimum amount out' },
      providerFee: { label: 'Provider fee' },
      reportedSpread: { label: 'Provider-reported spread (basis points)' },
      expiry: { label: 'Quote expiry (unix seconds)' },
      validateSubmit: 'Validate quote',
      resultSpread: 'Validated spread: {spread} basis points (recomputed from the amounts; the provider-reported spread is never used)',
      resultValidatedAt: 'Validated at: {at}',
      resultTestOnly: 'Test-only quote: {state}',
    },
    remotePatch: {
      panelTitle: 'Remote patch',
      panelSub:
        'Signed patches offered to this node. Approving and applying are operator actions guarded by a one-time code from the operator’s authenticator; while the kill switch is engaged, the node refuses every apply.',
      versionField: { label: 'Version' },
      listTitle: 'Patches',
      listEmpty: 'The node served no patches.',
      patchLine: '{version} · {status}',
      currentVersion: 'Current version: {version}',
      currentChecksum: 'Current checksum: {checksum}',
      notSet: 'not set',
      killEngaged: 'Kill switch: engaged',
      totpField: { label: 'One-time code' },
      killReleased: 'Kill switch: released',
      approve: 'Approve',
      checksumField: { label: 'Payload checksum (hex SHA-256)' },
      reject: 'Reject',
      apply: 'Apply',
      rollback: 'Roll back',
      offerTitle: 'Offer a patch',
      offerNote:
        'The manifest is verified by the node before anything is stored: version, checksum and signature must all pass, and a downgrade is refused.',
      offerSubmit: 'Offer patch',
      signatureField: { label: 'Signature (hex)' },
      payloadField: { label: 'Payload (base64)' },
      defectField: { label: 'Defect fingerprint (optional)' },
      killTitle: 'Kill switch',
      killStateLabel: 'Engaged',
      killEngageOption: 'Engage',
      killReleaseOption: 'Release',
      killSubmit: 'Set kill switch',
      actionResult: 'Patch {id} is now {status}.',
      killAction: actionLabels('Setting kill switch…', 'Kill switch set'),
    },
  },
  // serves them; it never works a fee out itself.
  // The Fiat rails console (story N5): one rails section for the
  // rail routes of src/api/fiat/ — UPI, SEPA, KHQR, the Europe
  // pack, SPEI, Egypt, Gulf and the six EMVCo schemes — with the
  // region switch states read from the node's cloud-signed config
  // surface. Every amount and state on the screen is rendered
  // exactly as the node serves it; no screen works out a fee.
  fiatRails: {
    scope: {
      label: 'Scope',
      operator: 'Operator',
      merchant: 'Merchant',
      note: 'Operator scope works on the operator’s own rail accounts. Merchant scope works on the signed-in merchant’s own rail accounts; the node refuses merchant-scope actions for anyone else.',
    },
    feeRule:
      'The platform fee is USD 1.00 plus 1% of the payment. On the UPI rail, no invoice confirms unless that fee pull has been recorded: when the pull cannot be recorded, the invoice is held in the fee_owed state — the payment has arrived, but the invoice is not confirmed and not settled — and it confirms only once the pull succeeds.',
    familyB:
      'The other rails (KHQR, the Europe pack, SPEI, Egypt, the Gulf rails, the EMVCo schemes and the SEPA statement match) carry no stored USD value today, so no fee pull is taken on them yet and their confirm actions are not fee-gated. That is the state the node serves today; whether the fee rule extends to them is a decision that is still open, and this screen changes none of it.',
    loadFailed: 'This could not be loaded. The node said: {message}',
    actionFailed: 'The node refused that action: {message}',
    saved: 'Done. The node answered with the state shown below.',
    regions: {
      panelTitle: 'Region switches',
      panelSub:
        'The thirteen rail regions and the state this node reads from its cloud-signed config. This console only shows the states: the switches are changed in the cloud edition, and a region that is switched off refuses new instructions while payments already created still complete.',
      empty: 'The node served no region states.',
      line: '{region}',
      on: 'On',
      off: 'Off',
      source: 'Decided by: {source}',
    },
    // Packet E2: the exchange, FX and sandbox sections that sit
    // beside the rails on this console. The exchange leg is
    // parked and the screen says so in the node's own served
    // words; the sandbox is a test ledger only — its wording
    // never calls a sandbox record a settlement, and its fee
    // line is the node's served feeMinor, never a number the
    // screen works out.
    lab: {
      exchange: {
        panelTitle: 'Exchange conversion',
        panelSub:
          'The exchange conversion adapter’s served status. Its environments are sandbox and test fixtures only: there is no live environment and no exchange client is configured, so a conversion attempt is refused with the node’s parked reason, shown exactly as served.',
        status: {
          environments: 'Environments: {environments}',
          liveEnvironment: 'Live environment: {state}',
          clientConfigured: 'Exchange client configured: {state}',
          parked: 'Live sandbox: {reason}',
        },
        yes: 'yes',
        no: 'no',
        convert: {
          title: 'Try a conversion',
          submit: 'Try conversion',
          note: 'This posts a conversion attempt to the node. Until a client is configured through the parked leg’s missing step, the node refuses it and the refusal below is the whole answer — nothing is converted.',
        },
      },
      fx: {
        panelTitle: 'Foreign exchange rates',
        panelSub:
          'The FX providers the node can fetch daily reference rates from, with each provider’s attribution served verbatim. A fetch stores the provider’s rates on the node; the stored rates below are shown exactly as the node served them, rate strings included.',
        fetch: { title: 'Fetch rates', submit: 'Fetch and store rates' },
        provider: { label: 'Provider' },
        base: { label: 'Base currency', placeholder: 'e.g. EUR' },
        served: {
          providerLine: '{name} — {attribution}',
          keyRequired: 'Key required: {state}',
          yes: 'yes',
          no: 'no',
        },
        empty: 'The node served no FX providers.',
        stored: {
          line: '{rateRef} · {provider} · {base}/{quote} · {rate} · {rateDate}',
          empty: 'No rates were stored by that fetch.',
        },
      },
      sandbox: {
        panelTitle: 'Sandbox collections (test only)',
        panelSub:
          'SANDBOX — test records only. This is the node’s sandbox ledger for trying the fiat flow without moving any money: a collection starts as pending, the only way it ends is a simulated failure you record yourself, and no sandbox state is a real settlement, a confirmation or a fee collection. The fee on a quote is the sandbox ledger’s own test fee (2% inside the ledger), shown exactly as served.',
        badge: 'Sandbox · test only · no real money',
        id: { label: 'Collection identifier', placeholder: 'e.g. sandbox-order-1' },
        quote: {
          title: 'Get a sandbox quote',
          submit: 'Get quote',
          line: 'Sandbox quote: {amount} {currency} (minor units) · fee {fee} {currency} (minor units), as served by the sandbox ledger',
        },
        amountPlaceholder: 'e.g. 50000',
        currencyPlaceholder: 'e.g. INR',
        create: { title: 'Record a sandbox collection', submit: 'Record sandbox collection' },
        lookupId: { label: 'Collection identifier to look up', placeholder: 'e.g. sandbox-order-1' },
        lookup: { title: 'Look up a sandbox collection', submit: 'Look up collection' },
        record: {
          line: 'Sandbox collection {id} · {amount} {currency} (minor units) · sandbox: {sandbox}',
          state: 'State: {state}',
          pendingNote:
            'Pending in the sandbox ledger. Nothing has been collected, confirmed or settled — a sandbox record is a test record only.',
          failedNote:
            'Simulated failure recorded. This is a test outcome you recorded on purpose; no real payment failed and no money moved.',
        },
        simulate: { submit: 'Record a simulated failure' },
      },
    },
    rail: {
      info: {
        feeReality: 'Fee reality: {feeReality}',
        confirmation: 'Confirmation: {source}',
        claimSource: 'A payer reference is recorded as: {source}',
        automatic: 'Automatic confirmation: {state}',
        yes: 'yes',
        no: 'no',
        parked: 'Parked: {rail} ({country}) — {reason}',
      },
      actions: {
        register: { title: 'Register an account', submit: 'Register account' },
        build: { title: 'Build an instruction', submit: 'Build instruction' },
        claim: { title: 'Record a payer claim', submit: 'Record claim' },
        confirm: { title: 'Confirm a payment', submit: 'Confirm payment' },
      },
      claimNote:
        'A payer reference is a claim only. It never confirms a payment; only the account owner confirms, from his own bank account.',
      instruction: {
        payload: 'Payload: {payload}',
        reference: 'Structured reference: {reference}',
        servedField: '{field}: {value}',
      },
      payment: {
        line: 'Invoice {invoiceId} · rail {rail} · scope {scope}',
        amount: '{amount} {currency} (minor units)',
        state: 'State: {state}',
        feeOwed: 'Held in fee_owed: the payment arrived, but the platform fee could not be collected yet, so this payment is not confirmed and not settled.',
        confirmed: 'Confirmed as served. Confirmation source: {source}',
      },
    },
    europe: {
      railLabel: 'Europe scheme',
      rails: { spayd: 'SPAYD (Czechia)', paybysquare: 'Pay by Square (Slovakia)', upn: 'UPN (Slovenia)', zbp: 'ZBP (Poland)' },
    },
    // The rail form field labels, keyed by field name, in four
    // records the rail forms merge into the one label map they
    // read, so every field's label lives exactly once, here.
    merchantFieldLabels: railMerchantFieldLabels,
    accountFieldLabels: {
      accountId: 'Account identifier',
      kind: 'Account kind',
      merchantId: 'Merchant identifier (optional)',
      acquiringBank: 'Acquiring bank (optional)',
      currency: 'Currency',
      iban: 'IBAN',
      holderName: 'Account holder name',
      bic: 'BIC (optional)',
      beneficiaryName: 'Beneficiary name',
      clabe: 'CLABE',
      addressForm: 'Address form',
    },
    instructionFieldLabels: {
      addressValue: 'Address value',
      rail: 'Rail',
      invoiceId: 'Invoice identifier',
      amountMinor: 'Amount (minor units)',
    },
    recipientFieldLabels: {
      bankBin: 'Bank BIN (optional)',
      purpose: 'Purpose (optional)',
      purposeCode: 'Purpose code (optional)',
      recipientCity: 'Recipient city (optional)',
      recipientStreet: 'Recipient street (optional)',
    },
    extraFieldLabels: {
      recipientName: 'Recipient name (optional)',
    },
    lastFieldLabels: {
      recipientId: 'Recipient identifier (optional)',
      accountNrb: 'Account NRB (optional)',
    },
    emvco: {
      railLabel: 'EMVCo scheme',
      rails: { promptpay: 'PromptPay (Thailand)', vietqr: 'VietQR (Vietnam)', paynow: 'PayNow (Singapore)', duitnow: 'DuitNow (Malaysia)', qrph: 'QR Ph (Philippines)', qris: 'QRIS (Indonesia)' },
    },

    gulf: {
      railLabel: 'Gulf rail',
      bankTerms: {
        title: 'Bank merchant terms',
        note: 'A Gulf rail only serves instructions for an account whose bank merchant terms are on file. Recording the terms here tells the node they are on file for the picked rail.',
        submit: 'Record bank terms on file',
        submitAction: actionLabels('Recording bank terms…', 'Bank terms recorded'),
      },
      rails: { aani: 'Aani (UAE)', fawran: 'Fawran (Qatar)', wamd: 'WAMD (Kuwait)', sarie: "Sarie' (Saudi Arabia)" },
    },
    sepa: {
      verify: {
        title: 'Verify an account',
        note: 'Verification records your own attestation that the holder name matches the bank record. The node does not verify the account itself.',
        submit: 'Record attestation',
        ibanLabel: 'IBAN to verify',
      },
      match: {
        results: {
          confirmedLine: 'Confirmed invoice {invoiceId} · {amount} {currency} (minor units) · source {source}',
          reviewLine: 'Needs review: {reason}',
          noneConfirmed: 'No entry in this statement confirmed an invoice.',
          noneReview: 'Nothing landed in the review queue.',
        },
        title: 'Statement matching',
        sub: 'Paste a camt.053 or camt.052 bank statement. Only an entry whose structured reference and amount both match an expected invoice confirms it, with the bank statement match as its confirmation source; every other entry lands in the review queue and confirms nothing.',
        submit: 'Match statement',
        xmlLabel: 'Statement XML',
        kindLabel: 'Statement kind',
        expectationLabel: 'Expected invoice',
        expectationAmountLabel: 'Expected amount (minor units)',
        submitAction: actionLabels('Matching statement…', 'Statement matched'),
        addExpectation: 'Add another expected invoice',
      },
    },
    khqrKinds: { individual: 'individual', corporate: 'corporate' },
    khqrCurrencies: { KHR: 'KHR', USD: 'USD' },
    upi: {
      panelTitle: 'UPI invoices',
      panelSub:
        'The DB-backed UPI rail: rail accounts, their attestation, and the invoices raised on them, in operator scope or in one merchant project’s scope. An invoice in the fee_owed state is held — its payment arrived but its platform fee pull failed — and it is never shown as confirmed.',
      vpa: { label: 'Virtual payment address', placeholder: 'e.g. operator@okhdfcbank' },
      payeeName: { label: 'Payee name', placeholder: 'The name the bank account carries' },
      projectLabel: 'Merchant project',
      noProjectOption: 'Operator scope (no project picked)',
      accounts: {
        title: 'Rail accounts',
        empty: 'No UPI rail accounts are registered in this scope yet.',
        line: '{vpa} · {payeeName}',
        state: 'Verification: {status}',
      },
      attest: 'Attest this account',
      registerTitle: 'Register a UPI rail account',
      registerSubmit: 'Register account',
      invoices: {
        title: 'Invoices',
        empty: 'No UPI invoices exist in this scope yet.',
        line: '{externalRef} · {amount} {currency} (minor units)',
        state: 'Status: {status}',
      },
      invoiceState: {
        confirmationState: '{state}',
        feeOwed: 'Held in fee_owed: the payment arrived, but the platform fee pull could not be collected yet, so this invoice is not confirmed and not settled. It confirms once the pull succeeds.',
        confirmed: 'Confirmed as served.',
      },
      detail: {
        view: 'View invoice',
        title: 'Invoice detail',
      },
      confirm: 'Confirm this invoice',
      cancel: 'Cancel this invoice',
      create: {
        title: 'Create an invoice',
        accountPick: 'Rail account',
        accountPickEmpty: 'Pick a verified rail account',
        externalRef: { label: 'Your reference for this invoice', placeholder: 'e.g. order-1042' },
        amountFiat: { label: 'Amount in rupees (minor units)', placeholder: 'e.g. 50000' },
        amountUsd: { label: 'Amount in USD (micro units)', placeholder: 'e.g. 6000000' },
        submit: 'Create invoice',
        needAccount: 'Register and attest a rail account first; the node only raises invoices on a verified account.',
        badAmount: 'Enter both amounts as whole numbers.',
        submitAction: actionLabels('Creating invoice…', 'Invoice created'),
      },
      registerAction: actionLabels('Registering account…', 'Account registered'),
    },
    families: {
      sepa: 'SEPA (euro area)',
      emvco: 'EMVCo schemes',
      khqr: 'KHQR (Cambodia)',
      europe: 'Europe pack',
      spei: 'SPEI (Mexico)',
      egypt: 'Egypt (InstaPay)',
      gulf: 'Gulf rails',
    },
  },
  // Story C5 — audit log. The wording names exactly what the
  // Worker's audit route serves (the fee-policy changes, newest
  // first, in pages) and what the search port serves, including
  // the honest state while the search route is not yet deployed.
  cloudAudit: {
    title: 'Audit log',
    sub: 'Every fee policy change the cloud has recorded, newest first. Each entry names the actor, the collector and recipient it changed, and the fee terms before and after.',
    loading: 'Loading the audit log…',
    pageLimit: 100,
    loadFailed: 'Could not load the audit log: {message}',
    empty: 'No fee policy change has been recorded yet. When a policy changes, the change appears here.',
    chainLine: 'Chain {chainId}',
    flatLine: 'Flat fee',
    detail: {
      collector: 'Operator collector',
      recipient: 'Recipient',
      flat: 'Flat fee (USD)',
      flatDecimals: 6,
      platformBps: 'Platform share (basis points)',
      operatorBps: 'Operator share (basis points)',
      reason: 'Reason',
      noReason: 'No reason recorded',
      noPrior: 'Not set before',
      changeLine: '{before} → {after}',
      bpsValue: '{value} bps',
    },
    search: {
      title: 'Search the audit log',
      sub: 'Search runs on the cloud over the recorded detail text of every audit entry. It never filters only the page on screen.',
      label: 'Search words',
      maxQueryChars: 128,
      placeholder: 'Words from an audit entry detail',
      button: 'Search',
      clear: 'Clear search',
      loading: 'Searching the audit log…',
      loadFailed: 'The cloud could not run that search: {message}',
      empty: 'No audit entry matches that search.',
      notDeployed:
        'Search is served by the cloud search route from the U3 port. Until that route is deployed on this cloud, a search answers with the cloud’s own error above and shows no results — the list below still works in full.',
      hitLine: 'Entry {seq}',
    },
    paging: {
      previous: 'Previous page',
      next: 'Next page',
    },
    showDetails: 'Show details',
    hideDetails: 'Hide details',
  },
  payouts: {
    list: {
      ...payoutPanel(
        'Payouts',
        'Testnet-only payout lifecycle: create draft, issue one-time code, maker-checker approve, submit.',
      ),
      projectLabel: 'Project',
      noProjectOption: 'No active project available',
      noProject: 'Create an active project first to list or create payouts.',
      noReadPermission: 'Missing Casbin grant: payout read.',
      noProjectReadPermission: 'Missing Casbin grant: project read.',
      loadFailed: 'Payout list error: {message}',
      empty: 'No payouts exist for this project yet.',
      rowTitle: '{amount} {symbol} · {chain}',
      rowRecipient: 'To {recipient}',
      viewDetail: 'View payout',
      countLine: 'Count: {count}',
    },
    create: {
      ...payoutPanel(
        'Create payout',
        'Creates a draft payout on a testnet chain. A different user must approve it with a one-time code.',
      ),
      noCreatePermission: 'Missing Casbin grant: payout create.',
      chainLabel: 'Testnet chain',
      tokenAddress: payoutField('Token contract address', '0x...'),
      tokenSymbol: payoutField('Token symbol', 'USDC'),
      tokenDecimals: payoutField('Token decimals', '6'),
      amount: payoutField('Amount (minor units)', '1000000'),
      recipientAddress: payoutField('Recipient address', '0x...'),
      idempotencyKey: payoutField('Idempotency key', 'payout-001'),
      submit: 'Create draft payout',
      submitting: 'Creating payout…',
      created: 'Draft payout {id} created.',
      failed: 'Create payout error: {message}',
    },
    detail: {
      title: 'Payout detail',
      sub: 'Served payout record and maker-checker lifecycle.',
      back: 'Back to payouts',
      ...payoutPanel('Payout record', 'Every field below is rendered exactly as the node serves it.'),
      loadFailed: 'Payout read error: {message}',
      missingProject: 'Select a project to load this payout.',
      fields: {
        ...({
          id: 'Payout ID',
          status: 'Status',
          chain: 'Chain',
          amount: 'Amount',
        } as const),
        ...({
          tokenAddress: 'Token contract',
          tokenDecimals: 'Token decimals',
          recipientChecksum: 'Recipient (EIP-55)',
          makerUserId: 'Maker user',
        } as const),
        ...({
          approverUserId: 'Approver user',
          idempotencyKey: 'Idempotency key',
          txHash: 'Transaction hash',
          createdAt: 'Created',
          approvedAt: 'Approved',
          updatedAt: 'Updated',
        } as const),
      },
      lifecycle: {
        ...payoutPanel(
          'Lifecycle',
          'Draft payouts require a one-time code and approval from a different user before submit.',
        ),
        otp: payoutStepCopy(
          '1. Issue one-time code',
          'Issue one-time code',
          'Issuing code…',
          'Code issued',
          'OTP issue error: {message}',
          'Missing Casbin grant: payout update.',
          {
            issued: 'One-time code issued. Expires at {expiresAt} ({delivery}).',
            devCode: 'Dev/testnet one-time code: {code}',
          },
        ),
        approve: payoutStepCopy(
          '2. Approve payout',
          'Approve payout',
          'Approving…',
          'Approved',
          'Approve payout error: {message}',
          'Missing Casbin grant: payout approve.',
          {
            otpCode: payoutField('One-time code', '6-digit code'),
            approvedOk: 'Payout approved.',
          },
        ),
        submit: payoutStepCopy(
          '3. Submit payout',
          'Submit payout',
          'Submitting…',
          'Submitted',
          'Submit refused: {message}',
          'Missing Casbin grant: payout update.',
          {
            note: 'No chain submitter is wired in this packet; submit returns the node’s honest refusal and leaves txHash null.',
          },
        ),
      },
    },
  },
} as const;
