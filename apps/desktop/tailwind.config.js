/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{js,ts,jsx,tsx}'],
  theme: {
    extend: {
      fontFamily: {
        sans: [
          'MiSans',
          'HarmonyOS Sans SC',
          'PingFang SC',
          'Microsoft YaHei UI',
          'Noto Sans SC',
          'system-ui',
          'sans-serif',
        ],
      },
      boxShadow: {
        float: '0 24px 60px -24px var(--shadow-color), 0 8px 24px -12px var(--shadow-color)',
        card: '0 18px 40px -24px var(--shadow-color)',
      },
    },
  },
  plugins: [],
};
