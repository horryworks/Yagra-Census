// SPDX-License-Identifier: AGPL-3.0-only
// Moving to another release (ADR-025): how a run goes, and the dialog that says what the
// move would do before it is made.

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Card } from '../../components/ui/Card';
import { Facts } from '../../components/ui/Facts';
import { Fields, FormError, FormFooter } from '../../components/ui/Form';
import { Modal } from '../../components/ui/Modal';
import { saveError } from '../../lib/ciForm';
import { runTitleKey, type Reach } from '../../lib/upgradeRun';
import {
  applyUpgrade,
  UPGRADE_ERRORS,
  type UpgradePlan,
  type UpgradeRun,
  type UpgradeState,
} from '../../services/api';

function errorKey(code: string | null): string {
  const known = (UPGRADE_ERRORS as readonly string[]).includes(code ?? '');
  return `settings.upgrade.runErrors.${known ? code : 'unknown'}`;
}

/** The latest run: the step it is at, or how it ended. A finished preparation says nothing here,
 *  since the release's own button carries on from it. */
export function RunCard({
  run,
  reach,
}: {
  run: UpgradeRun;
  reach: Reach;
}) {
  const { t } = useTranslation();
  if (run.mode === 'plan' && run.state === 'succeeded') return null;
  const gone = run.state === 'running' && reach === 'gone';
  const failed = run.state === 'failed' || gone;
  return (
    <Card title={t(runTitleKey(run, gone), { version: run.tag })}>
      {run.state === 'running' && !gone && (
        <p role="status">
          {reach === 'restarting'
            ? t('settings.upgrade.restarting')
            : `${t(`settings.upgrade.steps.${run.step}`)}…`}
        </p>
      )}
      {failed && (
        <p className="form-error" role="alert">
          {t(errorKey(gone ? 'not_healthy' : run.error))}
        </p>
      )}
      {failed && run.detail && <p className="mono">{run.detail}</p>}
      {run.backup && (run.state !== 'running' || gone) && (
        <p className="muted">
          {t('settings.upgrade.backup')}: <span className="mono">{run.backup}</span>
        </p>
      )}
    </Card>
  );
}

export function MoveModal({
  u,
  plan,
  onClose,
  onStarted,
}: {
  u: UpgradeState;
  plan: UpgradePlan;
  onClose: () => void;
  onStarted: (u: UpgradeState) => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [postgresOk, setPostgresOk] = useState(false);
  const back = u.releases.find((r) => r.tag === plan.tag)?.direction === 'rollback';
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      onStarted(await applyUpgrade(plan.id, postgresOk));
    } catch (e) {
      setError(saveError(e, t).message);
      setBusy(false);
    }
  };
  const title = t(back ? 'settings.upgrade.moveBack' : 'settings.upgrade.move', {
    version: plan.tag,
  });
  return (
    <Modal
      title={title}
      onClose={onClose}
      footer={
        <FormFooter
          busy={busy}
          canSubmit={plan.blocker === null && (plan.postgres === null || postgresOk)}
          onClose={onClose}
          onSubmit={() => void submit()}
          submitLabel={title}
        />
      }
    >
      <Fields>
        <Facts
          items={[
            {
              key: 'version',
              label: t('settings.upgrade.version'),
              value: `v${u.version} → ${plan.tag}`,
            },
            {
              key: 'database',
              label: t('settings.upgrade.plan.database'),
              value:
                plan.migrations.length === 0
                  ? t('settings.upgrade.plan.none')
                  : plan.migrations.map((m) => (
                      <div key={m.version}>
                        {m.version} {m.description}
                      </div>
                    )),
            },
            ...(plan.postgres
              ? [
                  {
                    key: 'postgres',
                    label: t('settings.upgrade.plan.postgres'),
                    value: `${plan.postgres.from} → ${plan.postgres.to}`,
                  },
                ]
              : []),
            {
              key: 'back',
              label: t('settings.upgrade.plan.back'),
              value: plan.can_return ? (
                t('settings.upgrade.plan.backYes')
              ) : (
                <span className="field-error">
                  {t('settings.upgrade.plan.backNo', { version: u.version })}
                </span>
              ),
            },
          ]}
        />
        {plan.postgres && (
          <label className="settings-check">
            <input
              type="checkbox"
              checked={postgresOk}
              onChange={(e) => setPostgresOk(e.target.checked)}
            />
            {t('settings.upgrade.postgresOk')}
          </label>
        )}
        {plan.blocker ? (
          <FormError error={t(`settings.upgrade.blockers.${plan.blocker}`)} />
        ) : (
          <p>
            {back
              ? t('settings.upgrade.keepsData', { version: u.version })
              : t('settings.upgrade.consequence')}
          </p>
        )}
        <FormError error={error} />
      </Fields>
    </Modal>
  );
}
