//! Roles, permissions and the authenticated identity (E02-04, E02-05).
//!
//! The identity provider assigns *roles* (see `deploy/rauthy/bootstrap/roles.json`); the backend never checks roles
//! directly but asks whether the identity holds a *permission*. The role → permission matrix lives here and is the
//! single source of truth for the documentation in `docs/identity.md` (a test keeps both in sync).

use std::{collections::BTreeSet, fmt};

/// A role a user or service account can hold. The identifier is the name of the role at the identity provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// Business owner / administrator of the tenant.
    Owner,
    Accountant,
    /// Clerk: prepares documents and master data, but neither releases nor books them.
    Clerk,
    /// Read-only access to business data.
    Reader,
    /// External tax advisor.
    TaxAdvisor,
    /// Tax auditor (Betriebsprüfer): read-only, access limited in time (see `access_expires_at`).
    Auditor,
    /// Service account of the AI assistant.
    AiService,
}

impl Role {
    pub const ALL: [Role; 7] = [
        Role::Owner,
        Role::Accountant,
        Role::Clerk,
        Role::Reader,
        Role::TaxAdvisor,
        Role::Auditor,
        Role::AiService,
    ];

    /// Name of the role at the identity provider.
    pub const fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Accountant => "accountant",
            Role::Clerk => "clerk",
            Role::Reader => "reader",
            Role::TaxAdvisor => "tax-advisor",
            Role::Auditor => "auditor",
            Role::AiService => "ai-service",
        }
    }

    /// Parses the name of a role; `None` for roles this application does not know (e.g. the provider's own).
    pub fn from_name(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|role| role.as_str() == name)
    }

    /// The permissions granted by this role.
    pub const fn permissions(self) -> &'static [Permission] {
        use Permission::*;
        match self {
            Role::Owner => &[
                UsersManage,
                SettingsManage,
                FederationManage,
                MasterDataRead,
                MasterDataWrite,
                DocumentsRead,
                DocumentsWrite,
                DocumentsRelease,
                BookingsRead,
                BookingsWrite,
                ReportsRead,
                TaxSubmit,
                ExportsCreate,
                AuditRead,
                AiUse,
            ],
            Role::Accountant => &[
                MasterDataRead,
                MasterDataWrite,
                DocumentsRead,
                DocumentsWrite,
                DocumentsRelease,
                BookingsRead,
                BookingsWrite,
                ReportsRead,
                TaxSubmit,
                ExportsCreate,
                AuditRead,
                AiUse,
            ],
            Role::Clerk => &[
                MasterDataRead,
                MasterDataWrite,
                DocumentsRead,
                DocumentsWrite,
                BookingsRead,
                AiUse,
            ],
            Role::Reader => &[MasterDataRead, DocumentsRead, BookingsRead, ReportsRead],
            Role::TaxAdvisor => &[
                MasterDataRead,
                DocumentsRead,
                BookingsRead,
                ReportsRead,
                ExportsCreate,
            ],
            Role::Auditor => &[
                MasterDataRead,
                DocumentsRead,
                BookingsRead,
                ReportsRead,
                ExportsCreate,
                AuditRead,
            ],
            Role::AiService => &[MasterDataRead, DocumentsRead, BookingsRead, AiService],
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An action a use case may require. Named `<resource>.<action>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    /// Invite users, assign roles, deactivate accounts.
    UsersManage,
    /// Company data and tenant settings (bank connections, numbering, …).
    SettingsManage,
    /// Link and unlink business partners (federation).
    FederationManage,
    MasterDataRead,
    MasterDataWrite,
    DocumentsRead,
    DocumentsWrite,
    /// Release (issue) a document, which makes it immutable.
    DocumentsRelease,
    BookingsRead,
    BookingsWrite,
    ReportsRead,
    /// Transmit tax returns (ELSTER).
    TaxSubmit,
    /// DATEV export, GoBD data access, full data export.
    ExportsCreate,
    /// Read the audit log and the procedure documentation.
    AuditRead,
    /// Use the AI assistant on behalf of a user.
    AiUse,
    /// Machine access of the AI service (indexing, tool calls).
    AiService,
}

impl Permission {
    pub const ALL: [Permission; 16] = [
        Permission::UsersManage,
        Permission::SettingsManage,
        Permission::FederationManage,
        Permission::MasterDataRead,
        Permission::MasterDataWrite,
        Permission::DocumentsRead,
        Permission::DocumentsWrite,
        Permission::DocumentsRelease,
        Permission::BookingsRead,
        Permission::BookingsWrite,
        Permission::ReportsRead,
        Permission::TaxSubmit,
        Permission::ExportsCreate,
        Permission::AuditRead,
        Permission::AiUse,
        Permission::AiService,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Permission::UsersManage => "users.manage",
            Permission::SettingsManage => "settings.manage",
            Permission::FederationManage => "federation.manage",
            Permission::MasterDataRead => "masterdata.read",
            Permission::MasterDataWrite => "masterdata.write",
            Permission::DocumentsRead => "documents.read",
            Permission::DocumentsWrite => "documents.write",
            Permission::DocumentsRelease => "documents.release",
            Permission::BookingsRead => "bookings.read",
            Permission::BookingsWrite => "bookings.write",
            Permission::ReportsRead => "reports.read",
            Permission::TaxSubmit => "tax.submit",
            Permission::ExportsCreate => "exports.create",
            Permission::AuditRead => "audit.read",
            Permission::AiUse => "ai.use",
            Permission::AiService => "ai.service",
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The identity is authenticated but lacks the required permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("missing permission `{0}`")]
pub struct Forbidden(pub Permission);

/// An authenticated user or service account, derived from a validated access token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Stable user id (`sub` claim, the provider's user id).
    pub subject: String,
    pub username: Option<String>,
    pub name: Option<String>,
    pub email: Option<String>,
    /// Known roles only; unknown roles are dropped.
    pub roles: BTreeSet<Role>,
}

impl Identity {
    /// All permissions granted by the identity's roles.
    pub fn permissions(&self) -> BTreeSet<Permission> {
        self.roles
            .iter()
            .flat_map(|role| role.permissions().iter().copied())
            .collect()
    }

    pub fn has(&self, permission: Permission) -> bool {
        self.roles
            .iter()
            .any(|role| role.permissions().contains(&permission))
    }

    /// Policy check for a use case: `Ok` if the identity holds `permission`.
    pub fn require(&self, permission: Permission) -> Result<(), Forbidden> {
        if self.has(permission) {
            Ok(())
        } else {
            Err(Forbidden(permission))
        }
    }

    /// Actor string for the audit log (`user:<subject>`).
    pub fn actor(&self) -> String {
        format!("user:{}", self.subject)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(roles: &[Role]) -> Identity {
        Identity {
            subject: "u1".into(),
            username: None,
            name: None,
            email: None,
            roles: roles.iter().copied().collect(),
        }
    }

    /// The authorization matrix as a table: role, then the permissions it must hold – and no others.
    /// Keep in sync with `docs/identity.md`.
    fn matrix() -> Vec<(Role, Vec<Permission>)> {
        use Permission::*;
        vec![
            (
                Role::Owner,
                vec![
                    UsersManage,
                    SettingsManage,
                    FederationManage,
                    MasterDataRead,
                    MasterDataWrite,
                    DocumentsRead,
                    DocumentsWrite,
                    DocumentsRelease,
                    BookingsRead,
                    BookingsWrite,
                    ReportsRead,
                    TaxSubmit,
                    ExportsCreate,
                    AuditRead,
                    AiUse,
                ],
            ),
            (
                Role::Accountant,
                vec![
                    MasterDataRead,
                    MasterDataWrite,
                    DocumentsRead,
                    DocumentsWrite,
                    DocumentsRelease,
                    BookingsRead,
                    BookingsWrite,
                    ReportsRead,
                    TaxSubmit,
                    ExportsCreate,
                    AuditRead,
                    AiUse,
                ],
            ),
            (
                Role::Clerk,
                vec![
                    MasterDataRead,
                    MasterDataWrite,
                    DocumentsRead,
                    DocumentsWrite,
                    BookingsRead,
                    AiUse,
                ],
            ),
            (
                Role::Reader,
                vec![MasterDataRead, DocumentsRead, BookingsRead, ReportsRead],
            ),
            (
                Role::TaxAdvisor,
                vec![
                    MasterDataRead,
                    DocumentsRead,
                    BookingsRead,
                    ReportsRead,
                    ExportsCreate,
                ],
            ),
            (
                Role::Auditor,
                vec![
                    MasterDataRead,
                    DocumentsRead,
                    BookingsRead,
                    ReportsRead,
                    ExportsCreate,
                    AuditRead,
                ],
            ),
            (
                Role::AiService,
                vec![MasterDataRead, DocumentsRead, BookingsRead, AiService],
            ),
        ]
    }

    #[test]
    fn every_role_has_exactly_the_permissions_of_the_matrix() {
        let matrix = matrix();
        assert_eq!(matrix.len(), Role::ALL.len());
        for (role, expected) in matrix {
            let granted: BTreeSet<_> = role.permissions().iter().copied().collect();
            let expected: BTreeSet<_> = expected.into_iter().collect();
            assert_eq!(granted, expected, "permissions of {role}");
            for permission in Permission::ALL {
                let identity = identity(&[role]);
                assert_eq!(
                    identity.require(permission).is_ok(),
                    expected.contains(&permission),
                    "{role} / {permission}"
                );
            }
        }
    }

    #[test]
    fn only_the_owner_manages_users_settings_and_federation() {
        for permission in [
            Permission::UsersManage,
            Permission::SettingsManage,
            Permission::FederationManage,
        ] {
            for role in Role::ALL {
                assert_eq!(
                    role == Role::Owner,
                    role.permissions().contains(&permission)
                );
            }
        }
    }

    #[test]
    fn read_only_roles_never_write_or_release() {
        let writes = [
            Permission::MasterDataWrite,
            Permission::DocumentsWrite,
            Permission::DocumentsRelease,
            Permission::BookingsWrite,
            Permission::TaxSubmit,
        ];
        for role in [
            Role::Reader,
            Role::TaxAdvisor,
            Role::Auditor,
            Role::AiService,
        ] {
            for permission in writes {
                assert!(!role.permissions().contains(&permission), "{role}");
            }
        }
    }

    #[test]
    fn only_the_ai_service_account_holds_the_machine_permission() {
        for role in Role::ALL {
            assert_eq!(
                role == Role::AiService,
                role.permissions().contains(&Permission::AiService)
            );
        }
    }

    #[test]
    fn identity_without_roles_has_no_permissions() {
        let nobody = identity(&[]);
        assert!(nobody.permissions().is_empty());
        assert_eq!(
            nobody.require(Permission::DocumentsRead),
            Err(Forbidden(Permission::DocumentsRead))
        );
    }

    #[test]
    fn permissions_of_several_roles_are_combined() {
        let both = identity(&[Role::Reader, Role::TaxAdvisor]);
        assert!(both.has(Permission::ExportsCreate));
        assert!(!both.has(Permission::BookingsWrite));
        assert!(both.permissions().contains(&Permission::ReportsRead));
    }

    #[test]
    fn role_names_round_trip_and_unknown_names_are_rejected() {
        for role in Role::ALL {
            assert_eq!(Role::from_name(role.as_str()), Some(role));
        }
        assert_eq!(Role::from_name("offline_access"), None);
        assert_eq!(Role::from_name("Owner"), None);
    }

    #[test]
    fn permission_names_are_unique() {
        let names: BTreeSet<_> = Permission::ALL.iter().map(|p| p.as_str()).collect();
        assert_eq!(names.len(), Permission::ALL.len());
    }
}
