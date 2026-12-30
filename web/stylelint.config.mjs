/** The CSS half of DESIGN rule 1: in hand-written CSS, colour and type-size
 * declarations may only reference token variables — never literals.
 * The generated token files are the token source's own output and are
 * ignored here; scripts/lint-tokens.mjs covers TS/TSX the same way. */
/** @type {import('stylelint').Config} */
export default {
  plugins: ['stylelint-declaration-strict-value'],
  ignoreFiles: ['src/theme/**', 'dist/**', 'node_modules/**'],
  rules: {
    'scale-unlimited/declaration-strict-value': [
      ['/color/', 'background-color', 'font-size'],
      {
        ignoreValues: [
          'currentColor',
          'transparent',
          'inherit',
          'initial',
          'unset',
          'none',
          '/var\\(.+\\)/',
        ],
        disableFix: true,
      },
    ],
  },
};
