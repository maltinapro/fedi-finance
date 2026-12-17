import { lazy, Suspense, useState } from 'react'
import { BrowserRouter, Route, Routes } from 'react-router'
import { ApiProvider } from './api/ApiProvider.tsx'
import { AccessProvider } from './auth/Access.tsx'
import { AuthProvider } from './auth/AuthProvider.tsx'
import { Callback } from './auth/Callback.tsx'
import { createUserManager } from './auth/oidc.ts'
import { RequireAuth } from './auth/RequireAuth.tsx'
import { Shell } from './components/Shell.tsx'
import { ThemeProvider } from './components/ThemeProvider.tsx'
import type { AppConfig } from './config.ts'
import { I18nProvider } from './i18n/I18nProvider.tsx'
import { Accounting } from './pages/accounting/Accounting.tsx'
import { Company } from './pages/Company.tsx'
import { Home } from './pages/Home.tsx'
import { More } from './pages/More.tsx'
import { Partners } from './pages/Partners.tsx'
import { Placeholder } from './pages/Placeholder.tsx'
import { Setup } from './pages/Setup.tsx'
import { NotFound, SignedOut } from './pages/Status.tsx'

const HelpIndex = lazy(() =>
  import('./pages/help/Help.tsx').then((m) => ({ default: m.HelpIndex })),
)
const HelpChapter = lazy(() =>
  import('./pages/help/Help.tsx').then((m) => ({ default: m.HelpChapter })),
)

// Only referenced in development, so the production build drops the catalog.
const Catalog = import.meta.env.DEV ? lazy(() => import('./pages/Catalog.tsx')) : null

export function AppRoutes() {
  return (
    <Routes>
      <Route path="/auth/callback" element={<Callback />} />
      <Route path="/signed-out" element={<SignedOut />} />
      <Route
        element={
          <RequireAuth>
            <AccessProvider>
              <Shell />
            </AccessProvider>
          </RequireAuth>
        }
      >
        <Route index element={<Home />} />
        <Route
          path="documents"
          element={
            <Placeholder
              permissions={['documents.read']}
              icon="documents"
              title="documents.title"
              emptyTitle="documents.empty"
              emptyText="documents.emptyText"
            />
          }
        />
        <Route path="partners" element={<Partners />} />
        <Route path="accounting" element={<Accounting />} />
        <Route path="more" element={<More />} />
        <Route path="more/company" element={<Company />} />
        <Route path="setup" element={<Setup />} />
        <Route
          path="help"
          element={
            <Suspense fallback={null}>
              <HelpIndex />
            </Suspense>
          }
        />
        <Route
          path="help/:chapter"
          element={
            <Suspense fallback={null}>
              <HelpChapter />
            </Suspense>
          }
        />
        {Catalog && (
          <Route
            path="dev/catalog"
            element={
              <Suspense fallback={null}>
                <Catalog />
              </Suspense>
            }
          />
        )}
        <Route path="*" element={<NotFound />} />
      </Route>
    </Routes>
  )
}

export function App({ config }: { config: AppConfig }) {
  const [manager] = useState(() => createUserManager(config))
  return (
    <I18nProvider>
      <ThemeProvider>
        <AuthProvider manager={manager}>
          <ApiProvider config={config}>
            <BrowserRouter>
              <AppRoutes />
            </BrowserRouter>
          </ApiProvider>
        </AuthProvider>
      </ThemeProvider>
    </I18nProvider>
  )
}
