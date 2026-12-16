//! Adding a business partner by the domain of its FediFinance instance (E04-04).
//!
//! The user enters `f2.com`. This instance finds the partner with discovery ([`super::discovery`]), asks it to link up
//! as a partner ([`super::links`], unless a request is pending or the link is made), and saves the partner with the
//! source `federated`. What the partner releases about itself becomes the master data of the partner: the public view
//! as long as the instances are not linked, the partner view once they are. From then on every `Update` and fetch
//! ([`super::sync`]) refreshes these fields in the partner. Everything the partner does not release (numbers, payment
//! terms, contacts, notes, the role as customer or supplier) is kept by this instance and never overwritten.

use axum::{Json, extract::State, http::StatusCode};
use fedifinance_domain::{
    auth::Permission,
    masterdata::{is_valid_email, is_valid_vat_id},
};
use fedifinance_federation::{Actor, Domain, handshake::State as LinkState};
use fedifinance_infra::{
    InfraError,
    federation_links::StoredLink,
    masterdata::{EntityType, ListFilter, Version},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    Federation, enabled,
    links::{Action, LinkError, PartnerLink, parse_domain, to_link},
};
use crate::{
    AppState,
    auth::Authenticated,
    error::{ApiError, Problem},
    extract::ApiJson,
    masterdata::{Address, restore},
    partners::{Partner, PartnerData, PartnerSource, snapshot, validate},
};

/// What a partner released about itself that a partner record keeps. A value that is not released does not change the
/// record.
#[derive(Debug, Clone, PartialEq)]
struct Released {
    name: String,
    address: Option<Address>,
    email: Option<String>,
    phone: Option<String>,
    vat_id: Option<String>,
}

impl Released {
    fn of(company: &Actor) -> Self {
        Self {
            name: company.name.trim().to_owned(),
            address: company.address.as_ref().map(|address| Address {
                street: address.street.clone(),
                postal_code: address.postal_code.clone(),
                city: address.city.clone(),
                country: address.country.clone(),
            }),
            // A partner's instance is not trusted to send well-formed values; what does not fit is left out.
            email: company.email.clone().filter(|email| is_valid_email(email)),
            phone: company.phone.clone(),
            vat_id: company
                .vat_id
                .clone()
                .filter(|vat_id| is_valid_vat_id(vat_id)),
        }
    }

    fn apply(self, data: &mut PartnerData) {
        data.name = self.name;
        if let Some(address) = self.address {
            data.address = address;
        }
        data.email = self.email.or(data.email.take());
        data.phone = self.phone.or(data.phone.take());
        data.vat_id = self.vat_id.or(data.vat_id.take());
    }
}

fn invalid_data(error: ApiError) -> ApiError {
    tracing::warn!(
        ?error,
        "federation partner: the released master data is invalid"
    );
    ApiError::bad_gateway("the partner released invalid master data")
}

impl Federation {
    /// The partner that was added by `domain` (archived ones too).
    pub(super) async fn partner_of(&self, domain: &Domain) -> Result<Option<Version>, InfraError> {
        let filter = ListFilter {
            property: Some(("federation_domain".to_owned(), domain.to_string())),
            include_archived: true,
            ..ListFilter::default()
        };
        let (versions, _) = self
            .masterdata
            .list(EntityType::Partner, &filter, 1, 0)
            .await?;
        Ok(versions.into_iter().next())
    }

    /// Adds the instance behind `domain` as a business partner. It is found first (nothing is saved if it cannot
    /// be), then asked to link up unless it is linked or asked already, then saved with the data it released.
    pub async fn add_partner(
        &self,
        domain: &Domain,
        customer: bool,
        supplier: bool,
        by: &str,
    ) -> Result<(Version, StoredLink), ApiError> {
        if *domain == self.domain {
            return Err(LinkError::OwnDomain.into());
        }
        if self.partner_of(domain).await?.is_some() {
            return Err(ApiError::conflict("this partner was added already"));
        }
        let instance = self
            .discovery
            .resolve(domain.as_str())
            .await
            .map_err(LinkError::from)?;
        let template = || PartnerData {
            customer,
            supplier,
            name: String::new(),
            number: None,
            address: Address::default(),
            email: None,
            phone: None,
            vat_id: None,
            buyer_reference: None,
            e_invoice_profile: None,
            payment_terms_days: None,
            contacts: Vec::new(),
            notes: None,
            archived: false,
            source: PartnerSource::Federated,
            federation_domain: Some(domain.to_string()),
        };
        let mut data = template();
        Released::of(&instance.actor).apply(&mut data);
        validate(data).map_err(invalid_data)?;

        let pending = match self.links.get(domain.as_str()).await? {
            Some(stored) => matches!(
                to_link(&stored)?.state,
                LinkState::Requested | LinkState::Linked
            ),
            None => false,
        };
        if !pending {
            self.change_link(domain, Action::Request, by).await?;
        }

        // Once linked, the partner has released more than the public view.
        let mut data = template();
        let company = match self.profiles.get(domain.as_str()).await? {
            Some(profile) => serde_json::from_value(profile.data).map_err(ApiError::internal)?,
            None => instance.actor,
        };
        Released::of(&company).apply(&mut data);
        let data = validate(data).map_err(invalid_data)?;
        let saved = self
            .masterdata
            .save(
                EntityType::Partner,
                Uuid::new_v4(),
                &snapshot(&data)?,
                by,
                true,
            )
            .await?
            .ok_or_else(|| ApiError::internal("the partner was not created"))?;
        let link = self
            .links
            .get(domain.as_str())
            .await?
            .ok_or_else(|| ApiError::internal("the link to the partner is missing"))?;
        Ok((saved.version, link))
    }

    /// Takes over what the linked partner `domain` released (`company`) into the partner that was added by its domain.
    /// A failure is only logged: the next `Update` or a manual sync tries again.
    pub(super) async fn refresh_partner(&self, domain: &Domain, actor_url: &str, company: &Actor) {
        if let Err(error) = self.try_refresh_partner(domain, actor_url, company).await {
            tracing::warn!(?error, %domain, "federation partner: the partner could not be refreshed");
        }
    }

    async fn try_refresh_partner(
        &self,
        domain: &Domain,
        actor_url: &str,
        company: &Actor,
    ) -> Result<(), ApiError> {
        let Some(partner) = self.partner_of(domain).await? else {
            return Ok(());
        };
        let released = Released::of(company);
        self.masterdata
            .update(
                EntityType::Partner,
                partner.entity_id,
                actor_url,
                false,
                |current| {
                    let current =
                        current.ok_or_else(|| ApiError::internal("the partner is missing"))?;
                    let mut data: PartnerData = restore(current)?;
                    released.apply(&mut data);
                    snapshot(&validate(data)?)
                },
            )
            .await?;
        Ok(())
    }
}

/// Request to add a partner by the domain of its FediFinance instance.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AddFederatedPartner {
    /// Domain of the partner's FediFinance instance, e.g. `f2.com` (no scheme, no path).
    #[schema(example = "f2.com")]
    pub domain: String,
    /// The partner buys from the company.
    #[serde(default)]
    pub customer: bool,
    /// The partner sells to the company.
    #[serde(default)]
    pub supplier: bool,
}

/// The partner that was added and the state of the link to its instance.
#[derive(Debug, Serialize, ToSchema)]
pub struct FederatedPartner {
    pub partner: Partner,
    pub link: PartnerLink,
}

/// Adds a business partner by the domain of its FediFinance instance: finds the instance, asks it to link up (unless
/// that happened already) and saves the partner with the source `federated` and the data it released. While the
/// instance has not accepted, only its public data is known; it is completed when the link is made.
#[utoipa::path(
    post,
    path = "/api/v1/partners/federated",
    tag = "partners",
    security(("bearer" = [])),
    request_body = AddFederatedPartner,
    responses(
        (status = 201, description = "The partner was added", body = FederatedPartner),
        (status = 401, description = "The access token is missing, invalid or expired",
            body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The permission masterdata.write or federation.manage is missing",
            body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The federation is not enabled",
            body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The partner was added already, or the domain is blocked",
            body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The domain is invalid or the domain of this instance, or the partner is neither customer nor supplier",
            body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many lookups of partners",
            body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "The domain is not a reachable FediFinance instance, or it refused the request or released invalid data",
            body = Problem, content_type = "application/problem+json"),
    )
)]
pub async fn add_federated_partner(
    State(state): State<AppState>,
    Authenticated(identity): Authenticated,
    ApiJson(request): ApiJson<AddFederatedPartner>,
) -> Result<(StatusCode, Json<FederatedPartner>), ApiError> {
    identity.require(Permission::MasterDataWrite)?;
    identity.require(Permission::FederationManage)?;
    let federation = enabled(&state)?;
    let domain = parse_domain(&request.domain)?;
    if !request.customer && !request.supplier {
        return Err(ApiError::validation(vec![crate::error::FieldError::new(
            "customer",
            "the partner must be a customer, a supplier or both",
        )]));
    }
    let (version, link) = federation
        .add_partner(
            &domain,
            request.customer,
            request.supplier,
            &identity.actor(),
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(FederatedPartner {
            partner: Partner::try_from(&version)?,
            link: link.try_into()?,
        }),
    ))
}
