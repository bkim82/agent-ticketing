pub use api_types::{MemberRole, Organization, OrganizationWithRole};
use sqlx::{Executor, PgPool, Postgres, query_as};
use uuid::Uuid;

use super::{
    identity_errors::IdentityError,
    organization_members::{
        add_member, assert_admin as check_admin, assert_membership as check_membership,
        check_user_role as get_user_role,
    },
    projects::ProjectRepository,
};

pub struct OrganizationRepository<'a> {
    pool: &'a PgPool,
}

impl<'a> OrganizationRepository<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    pub async fn assert_membership(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
    ) -> Result<(), IdentityError> {
        check_membership(self.pool, organization_id, user_id).await
    }

    pub async fn fetch_organization(
        &self,
        organization_id: Uuid,
    ) -> Result<Organization, IdentityError> {
        query_as!(
            Organization,
            r#"
            SELECT
                id           AS "id!: Uuid",
                name         AS "name!",
                slug         AS "slug!",
                is_personal  AS "is_personal!",
                issue_prefix AS "issue_prefix!",
                created_at   AS "created_at!",
                updated_at   AS "updated_at!"
            FROM organizations
            WHERE id = $1
            "#,
            organization_id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(IdentityError::NotFound)
    }

    pub async fn ensure_shared_org_membership(
        &self,
        user_id: Uuid,
    ) -> Result<Organization, IdentityError> {
        let org = match find_organization_by_slug(self.pool, SHARED_ORG_SLUG).await? {
            Some(org) => org,
            None => {
                let mut tx = super::begin_tx(self.pool).await?;
                match create_shared_org_tx(&mut *tx).await? {
                    Some(org) => {
                        ProjectRepository::create_initial_project_tx(&mut tx, org.id)
                            .await
                            .map_err(|e| {
                                IdentityError::Database(sqlx::Error::Protocol(format!(
                                    "Failed to create initial project: {e}"
                                )))
                            })?;
                        tx.commit().await?;
                        org
                    }
                    // Another sign-in created it at the same moment.
                    None => {
                        tx.rollback().await?;
                        find_organization_by_slug(self.pool, SHARED_ORG_SLUG)
                            .await?
                            .ok_or(IdentityError::NotFound)?
                    }
                }
            }
        };

        add_member(self.pool, org.id, user_id, MemberRole::Admin).await?;
        Ok(org)
    }

    pub async fn check_user_role(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
    ) -> Result<Option<MemberRole>, IdentityError> {
        get_user_role(self.pool, organization_id, user_id).await
    }

    pub async fn assert_admin(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
    ) -> Result<(), IdentityError> {
        check_admin(self.pool, organization_id, user_id).await
    }

    pub async fn list_user_organizations(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<OrganizationWithRole>, IdentityError> {
        let orgs = sqlx::query_as!(
            OrganizationWithRole,
            r#"
            SELECT
                o.id           AS "id!: Uuid",
                o.name         AS "name!",
                o.slug         AS "slug!",
                o.is_personal  AS "is_personal!",
                o.issue_prefix AS "issue_prefix!",
                o.created_at   AS "created_at!",
                o.updated_at   AS "updated_at!",
                m.role         AS "user_role!: MemberRole"
            FROM organizations o
            JOIN organization_member_metadata m ON m.organization_id = o.id
            WHERE m.user_id = $1
            ORDER BY o.created_at DESC
            "#,
            user_id
        )
        .fetch_all(self.pool)
        .await?;

        Ok(orgs)
    }

    pub async fn update_organization_name(
        &self,
        org_id: Uuid,
        user_id: Uuid,
        new_name: &str,
    ) -> Result<Organization, IdentityError> {
        self.assert_admin(org_id, user_id).await?;

        let org = sqlx::query_as!(
            Organization,
            r#"
            UPDATE organizations
            SET name = $2
            WHERE id = $1
            RETURNING
                id           AS "id!: Uuid",
                name         AS "name!",
                slug         AS "slug!",
                is_personal  AS "is_personal!",
                issue_prefix AS "issue_prefix!",
                created_at   AS "created_at!",
                updated_at   AS "updated_at!"
            "#,
            org_id,
            new_name
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(IdentityError::NotFound)?;

        Ok(org)
    }
}

async fn find_organization_by_slug(
    pool: &PgPool,
    slug: &str,
) -> Result<Option<Organization>, sqlx::Error> {
    query_as!(
        Organization,
        r#"
        SELECT
            id           AS "id!: Uuid",
            name         AS "name!",
            slug         AS "slug!",
            is_personal  AS "is_personal!",
            issue_prefix AS "issue_prefix!",
            created_at   AS "created_at!",
            updated_at   AS "updated_at!"
        FROM organizations
        WHERE slug = $1
        "#,
        slug
    )
    .fetch_optional(pool)
    .await
}

const SHARED_ORG_SLUG: &str = "shared";
const SHARED_ORG_NAME: &str = "Shared";

/// Inserts the shared organization. Returns `None` if it already exists.
async fn create_shared_org_tx<'e, E>(executor: E) -> Result<Option<Organization>, sqlx::Error>
where
    E: Executor<'e, Database = Postgres>,
{
    sqlx::query_as::<_, Organization>(
        r#"
        INSERT INTO organizations (name, slug, is_personal, issue_prefix)
        VALUES ($1, $2, FALSE, $3)
        ON CONFLICT (slug) DO NOTHING
        RETURNING id, name, slug, is_personal, issue_prefix, created_at, updated_at
        "#,
    )
    .bind(SHARED_ORG_NAME)
    .bind(SHARED_ORG_SLUG)
    .bind(derive_issue_prefix(SHARED_ORG_NAME))
    .fetch_optional(executor)
    .await
}

/// Derive an issue prefix from an organization name.
/// Takes the first 3 uppercase letters from the name.
/// Examples: "Bloop" -> "BLO", "My Project" -> "MYP"
fn derive_issue_prefix(name: &str) -> String {
    let letters: String = name.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    let prefix: String = letters.chars().take(3).collect::<String>().to_uppercase();
    if prefix.is_empty() {
        "ISS".to_string()
    } else {
        prefix
    }
}
