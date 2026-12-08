import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './App.tsx'
import { loadConfig } from './config.ts'
import { EmptyState } from './design'
import './design/tokens.css'
import { I18nProvider, useI18n } from './i18n/I18nProvider.tsx'
import './styles.css'

function ConfigError() {
  const { t } = useI18n()
  return (
    <main className="page-center">
      <EmptyState tone="error" title={t('config.failedTitle')} text={t('config.failedText')} />
    </main>
  )
}

const root = createRoot(document.getElementById('root')!)

loadConfig().then(
  (config) =>
    root.render(
      <StrictMode>
        <App config={config} />
      </StrictMode>,
    ),
  () =>
    root.render(
      <StrictMode>
        <I18nProvider>
          <ConfigError />
        </I18nProvider>
      </StrictMode>,
    ),
)
