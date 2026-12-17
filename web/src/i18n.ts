// SPDX-License-Identifier: AGPL-3.0-only
// i18n (EN is canonical and the fallback; JA follows). Every user-facing string goes through t().
import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import enCommon from './locales/en/common.json';
import jaCommon from './locales/ja/common.json';

export const resources = {
  en: { common: enCommon },
  ja: { common: jaCommon },
} as const;

const initial = navigator.language.toLowerCase().startsWith('ja') ? 'ja' : 'en';

void i18n.use(initReactI18next).init({
  resources,
  lng: initial,
  fallbackLng: 'en',
  defaultNS: 'common',
  interpolation: { escapeValue: false },
});

export default i18n;
