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
