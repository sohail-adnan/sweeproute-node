import type { Config } from 'tailwindcss';
import defaultTheme from 'tailwindcss/defaultTheme';
import { tailwindTheme } from './src/theme/theme.generated';

// The design-value categories of DESIGN rule 1 (colours, spacing, type
// sizes, radii, shadows, the sans stack) are REPLACED by the generated
// token theme: a utility in those categories that does not resolve to a
// token value does not exist. Structural categories that are not design
// values (screens, font weights, z-index, flex) stay the framework
// defaults — rule 1 governs design values, not CSS mechanics.
// Width and max-width keep the framework defaults (they are functions
// of the spacing scale in the default theme, so they cannot be
// spread-merged); the token layout measures (rail width, shell and
// auth maxima) are layered in through `extend`.
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    ...defaultTheme,
    // The one non-default breakpoint: the rail/bottom-nav switch happens
    // at 821px, carried over from the retired style.css media queries.
    screens: { ...defaultTheme.screens, rail: '821px' },
    colors: tailwindTheme.colors,
    spacing: tailwindTheme.spacing,
    fontSize: tailwindTheme.fontSize,
    borderRadius: tailwindTheme.borderRadius,
    boxShadow: tailwindTheme.boxShadow,
    fontFamily: {
      sans: tailwindTheme.fontFamily.sans,
      mono: defaultTheme.fontFamily.mono,
      serif: defaultTheme.fontFamily.serif,
    },
    extend: {
      width: tailwindTheme.width,
      maxWidth: tailwindTheme.maxWidth,
    },
  },
  plugins: [],
} satisfies Config;
