import { useState } from 'react'
import { CheckCircle2, Circle } from 'lucide-react'
import { Link } from 'react-router-dom'
import { useQueryClient } from '@tanstack/react-query'
import { api } from '@/api/client'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input, Label } from '@/components/ui/input'
import { ErrorNotice } from '@/components/ErrorNotice'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { LicenceKeysCard } from '@/components/LicenceKeys'
import { GithubSignIn } from '@/components/GithubSignIn'
import { t } from '@/i18n'
import { rich } from '@/i18n/react'
import '@/i18n/en/install/installWizard'
import '@/i18n/en/core/setupGate'

function Step({ n, done, title, hint }: { n: number; done: boolean | null; title: string; hint: string }) {
  const Icon = done ? CheckCircle2 : Circle
  return (
    <li className="flex gap-3">
      <Icon className={done ? 'mt-0.5 size-5 shrink-0 text-success' : 'mt-0.5 size-5 shrink-0 text-muted-foreground'} aria-hidden />
      <div>
        <div className="font-semibold">{t('core.setupGate.stepTitle', { n, title })} <span className="sr-only">{done ? t('core.setupGate.done') : t('core.setupGate.todo')}</span></div>
        <p className="text-sm text-muted-foreground">{hint}</p>
      </div>
    </li>
  )
}

/** The Cfx.re account that becomes the txAdmin admin: checked on forum.cfx.re, and remembered by the panel when found. */
function CfxAccountCard() {
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState<string | null>(null)
  const [err, setErr] = useState<unknown>(null)
  const check = async () => {
    const n = name.trim()
    if (!n || busy) return
    setBusy(true)
    setFailure(null)
    setErr(null)
    try {
      const r = await api.checks.cfx(n)
      if (r.ok && r.identifier) {
        // A found account is remembered by the panel: the checklist and the wizard read it from there.
        await qc.invalidateQueries({ queryKey: ['profile'] })
        void qc.invalidateQueries({ queryKey: ['install-defaults'] })
      } else setFailure(r.message)
    } catch (e) {
      setErr(e)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Card>
      <CardHeader><CardTitle>{t('core.setupGate.accountTitle')}</CardTitle></CardHeader>
      <CardContent className="space-y-3">
        <p className="text-sm text-muted-foreground">{t('core.setupGate.accountWhy')}</p>
        <div className="space-y-1.5">
          <Label htmlFor="setup-cfx-username">{t('core.setupGate.accountUsername')}</Label>
          <div className="flex gap-2">
            <Input id="setup-cfx-username" value={name} onChange={(e) => { setName(e.target.value); setFailure(null) }} onKeyDown={(e) => { if (e.key === 'Enter') void check() }} autoComplete="off" spellCheck={false} />
            <Button disabled={busy || !name.trim()} onClick={() => void check()}>{t('core.setupGate.accountCheck')}</Button>
          </div>
        </div>
        <div aria-live="polite">{failure && <Alert tone="danger">{failure}</Alert>}</div>
        <ErrorNotice error={err} />
      </CardContent>
    </Card>
  )
}

/** Shown instead of the install wizard until a Cfx.re licence key and a Cfx.re account are saved and GitHub is signed in. All are done right here. */
export function SetupGate({ cfxReady, accountReady, githubReady }: { cfxReady: boolean | null; accountReady: boolean | null; githubReady: boolean | null }) {
  return (
    <div className="mx-auto max-w-3xl space-y-5">
      <h1 className="font-heading text-2xl font-bold">{t('core.setupGate.title')}</h1>
      <Alert tone="info">{t('core.setupGate.intro')}</Alert>
      {/* A way out that needs neither: a server that already exists is added without a licence key or GitHub. */}
      <p className="text-sm text-muted-foreground">{rich('install.installWizard.alreadyServerComputerLink', { link: (c) => <Link to="/?add=1" className="text-info underline underline-offset-4">{c}</Link> })}</p>
      <Card>
        <CardHeader><CardTitle>{t('core.setupGate.checklist')}</CardTitle></CardHeader>
        <CardContent>
          <ol className="space-y-4">
            <Step n={1} done={cfxReady} title={t('core.setupGate.cfxTitle')} hint={t('core.setupGate.cfxHint')} />
            <Step n={2} done={accountReady} title={t('core.setupGate.accountTitle')} hint={t('core.setupGate.accountHint')} />
            <Step n={3} done={githubReady} title={t('core.setupGate.githubTitle')} hint={t('core.setupGate.githubHint')} />
          </ol>
        </CardContent>
      </Card>
      {cfxReady === false && <LicenceKeysCard />}
      {accountReady === false && <CfxAccountCard />}
      {githubReady === false && <Card><CardHeader><CardTitle>{t('core.setupGate.githubTitle')}</CardTitle></CardHeader><CardContent><GithubSignIn /></CardContent></Card>}
    </div>
  )
}
