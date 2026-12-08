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
import { Home } from './pages/Home.tsx'
import { More } from './pages/More.tsx'
import { Placeholder } from './pages/Placeholder.tsx'
import { NotFound, SignedOut } from './pages/Status.tsx'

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
        <Route
          path="partners"
          element={
            <Placeholder
              permissions={['masterdata.read']}
              icon="customers"
              title="partners.title"
              emptyTitle="partners.empty"
              emptyText="partners.emptyText"
            />
          }
        />
        <Route
          path="accounting"
          element={
            <Placeholder
              permissions={['bookings.read', 'reports.read']}
              icon="articles"
              title="accounting.title"
              emptyTitle="accounting.empty"
              emptyText="accounting.emptyText"
            />
          }
        />
        <Route path="more" element={<More />} />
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
