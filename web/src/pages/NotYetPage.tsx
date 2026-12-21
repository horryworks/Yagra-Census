// SPDX-License-Identifier: AGPL-3.0-only
// A screen of the menu whose data has no way in yet (ADR-023 decision 9): VLANs, Costs. It says
// so, as an empty list does, and names where the data will come from.

import { useTranslation } from 'react-i18next';
import { EmptyState } from '../components/ui/EmptyState';
import { Page } from '../components/ui/Page';
import { PageHeader } from '../components/ui/PageHeader';

export function NotYetPage({ titleKey, textKey }: { titleKey: string; textKey: string }) {
  const { t } = useTranslation();
  return (
    <Page layout="list">
      <PageHeader title={t(titleKey)} />
      <EmptyState text={t(textKey)} />
    </Page>
  );
}
