import { NavLink, Outlet } from 'react-router'
import { useTenantName } from '../api/masterdata.ts'
import { useAuth } from '../auth/AuthProvider.tsx'
import { useAccess } from '../auth/Access.tsx'
import { isRole } from '../auth/permissions.ts'
import { AppIcon, Menu, MenuItem, SegmentedButton, type Theme } from '../design'
import { useI18n } from '../i18n/I18nProvider.tsx'
import { LOCALES } from '../i18n/messages.ts'
import { NAV_ITEMS, visible } from '../nav.ts'
import { NotificationBell } from './NotificationBell.tsx'
import { ShellIcon, type ShellIconName } from './icons.tsx'
import { useTheme } from './ThemeProvider.tsx'

const THEMES: readonly Theme[] = ['system', 'light', 'dark']

function NavIcon({ name }: { name: string }) {
  return name === 'accounting' ? (
    <ShellIcon name={name as ShellIconName} />
  ) : (
    <AppIcon name={name as Parameters<typeof AppIcon>[0]['name']} />
  )
}

/** App frame: header with tabs (bottom navigation on small screens), overflow menu and the page outlet. */
export function Shell() {
  const { t, locale, setLocale } = useI18n()
  const { theme, setTheme } = useTheme()
  const { me, can } = useAccess()
  const { logout } = useAuth()
  const tenantName = useTenantName()
  const items = visible(NAV_ITEMS, can)
  const displayName = me.name ?? me.username ?? me.email ?? me.subject
  const roles = me.roles.filter(isRole)

  return (
    <div className="shell">
      <a className="skip-link" href="#main">
        {t('a11y.skipToContent')}
      </a>
      <header className="shell-header">
        <NavLink to="/" className="shell-brand" aria-label={t('app.name')}>
          <span className="shell-logo" aria-hidden="true">
            <img src="/logo.svg" alt="" />
          </span>
          <span className="shell-brand-name">{t('app.name')}</span>
        </NavLink>
        <nav className="shell-nav" aria-label={t('a11y.mainNavigation')}>
          {items.map((item) => (
            <NavLink key={item.path} to={item.path} end={item.path === '/'}>
              <NavIcon name={item.icon} />
              <span>{t(item.label)}</span>
            </NavLink>
          ))}
        </nav>
        <NotificationBell />
        <Menu label={t('menu.options')}>
          <div className="menu-identity">
            <span className="menu-caption">{t('menu.tenant')}</span>
            <strong>{tenantName ?? t('app.name')}</strong>
          </div>
          <div className="menu-identity">
            <span className="menu-caption">{t('menu.signedInAs')}</span>
            <strong>{displayName}</strong>
            {roles.length > 0 && (
              <span className="menu-caption">
                {t('menu.roles')}: {roles.map((role) => t(`role.${role}`)).join(', ')}
              </span>
            )}
          </div>
          {/* The menu closes on any click inside; the segmented buttons stop it so a choice can be undone. */}
          <div
            className="menu-setting"
            onClick={(event) => event.stopPropagation()}
            role="presentation"
          >
            <SegmentedButton
              label={t('menu.language')}
              value={locale}
              options={LOCALES.map((value) => ({ value, label: t(`lang.${value}`) }))}
              onChange={setLocale}
            />
            <SegmentedButton
              label={t('menu.theme')}
              value={theme}
              options={THEMES.map((value) => ({ value, label: t(`theme.${value}`) }))}
              onChange={setTheme}
            />
          </div>
          <MenuItem danger onClick={() => void logout()}>
            <ShellIcon name="logout" />
            {t('menu.logout')}
          </MenuItem>
        </Menu>
      </header>
      <main id="main" className="shell-main" tabIndex={-1}>
        <Outlet />
      </main>
    </div>
  )
}
