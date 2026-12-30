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

export const text = {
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
    latestSplit: {
      title: 'Latest payment split',
      sub: 'Every payment splits three ways. The merchant share, your operator share and the platform share add up to the amount paid.',
      empty: 'No payments yet. Create your first invoice to see the split here.',
      createInvoice: 'Create invoice',
      seeAll: 'See all transactions',
      orderLine: 'Order {orderId} on {chain}.',
    },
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
      back: 'Back to overview',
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
    },
    form: {
      nameLabel: 'Merchant or project name',
      namePlaceholder: 'Online store',
      walletLabel: 'Merchant wallet address',
      walletPlaceholder: '0x wallet address',
      webhookLabel: 'Webhook address, optional',
      webhookPlaceholder: 'https://example.com/webhooks/sweeproute',
      feePayerLabel: 'Who pays the fee',
      feeMerchantAbsorbs: 'Merchant absorbs the fee',
      feeCustomerPays: 'Customer pays the fee on top',
      markupLabel: 'Your operator markup in percent, 0 to 15',
      secretTitle: 'Save these now. They are shown once only.',
      apiKeyLine: 'API key: {key}',
      webhookSecretLine: 'Webhook secret: {secret}',
      addMerchantSub:
        'The merchant keeps their own wallet. You never hold their money. After saving, give the merchant their API key once, in a safe way.',
      createProjectSub:
        'Fee status is shown on the merchant list before you rely on it. The API key and webhook secret are shown once.',
    },
    projects: {
      panelTitle: 'All projects',
      panelSub: 'A project is one merchant store with its own wallet, key and webhook.',
      empty: 'No projects yet. Create your first project.',
      walletWebhook: 'Wallet {address}. Webhook: {webhook}.',
      webhookNotSet: 'not set',
      create: 'Create project',
      sweepSettings: 'Sweep settings',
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
      saved: 'Sweep settings saved.',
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
      forgotNote:
        'Forgot your password? There is no email reset yet. Ask the node owner to help, then change the password under Security after signing in.',
      wrongCredentials: 'Email, password or two-factor code is wrong. Check them and try again.',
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
    },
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
} as const;

export type Text = typeof text;
