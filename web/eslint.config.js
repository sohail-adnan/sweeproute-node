import js from '@eslint/js';
import reactHooks from 'eslint-plugin-react-hooks';
import globals from 'globals';
import tseslint from 'typescript-eslint';

// Flat config. Two SweepRoute rules live here:
//  * the fetch ban (DESIGN section 6): the global fetch identifier may
//    only be called inside src/lib/api/client.ts — every other module
//    goes through the one typed client;
//  * react-hooks rules, as standard.
// (The react-refresh export rule is off on purpose: shadcn-style ui
// modules export their cva variants next to the component by design.)
export default tseslint.config(
  { ignores: ['dist', 'dist-cloud', 'src/theme/theme.generated.ts'] },
  {
    extends: [js.configs.recommended, ...tseslint.configs.recommended],
    files: ['**/*.{ts,tsx}'],
    languageOptions: {
      ecmaVersion: 2022,
      globals: globals.browser,
    },
    plugins: { 'react-hooks': reactHooks },
    rules: {
      ...reactHooks.configs.recommended.rules,
      'no-restricted-syntax': [
        'error',
        {
          selector: "CallExpression[callee.name='fetch']",
          message:
            'fetch is banned outside src/lib/api/client.ts — use the api client (DESIGN section 6).',
        },
      ],
    },
  },
  {
    files: ['src/lib/api/client.ts'],
    rules: { 'no-restricted-syntax': 'off' },
  },
);
