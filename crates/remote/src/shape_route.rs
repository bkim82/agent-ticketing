//! Registration of the REST snapshot route for each shape.
//!
//! The web app polls these routes for the rows of each shape (this fork does
//! not use ElectricSQL). `ShapeRoute::new` pairs a shape with its route.
//!
//! # Example
//!
//! ```ignore
//! use crate::shape_route::ShapeRoute;
//! use crate::shapes;
//!
//! let route = ShapeRoute::new(
//!     &shapes::PROJECTS_SHAPE,
//!     "/fallback/projects",
//!     fallback_list_projects,
//! );
//! ```

use axum::{extract::Query, handler::Handler, routing::get};
use serde::Deserialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    AppState,
    shape_definition::{ShapeDefinition, ShapeExport},
};

// =============================================================================
// HasQueryParams — structural trait linking handlers to their query extractor
// =============================================================================

/// Marker trait implemented for extractor tuples that include `Query<Q>`.
///
/// This links a fallback handler's query extractor to the declared query type,
/// ensuring the handler accepts the correct scope parameters.
/// Same pattern as `HasJsonPayload` in `mutation_definition`.
pub trait HasQueryParams<Q> {}

impl<Q> HasQueryParams<Q> for (Query<Q>,) {}
impl<A, Q> HasQueryParams<Q> for (A, Query<Q>) {}
impl<A, B, Q> HasQueryParams<Q> for (A, B, Query<Q>) {}
impl<A, B, C, Q> HasQueryParams<Q> for (A, B, C, Query<Q>) {}
impl<A, B, C, D, Q> HasQueryParams<Q> for (A, B, C, D, Query<Q>) {}

// =============================================================================
// Fallback query types — one per scope pattern
// =============================================================================

/// Query params for org-scoped fallback handlers (Org, OrgWithUser).
#[derive(Debug, Deserialize)]
pub struct OrgFallbackQuery {
    pub organization_id: Uuid,
}

/// Query params for project-scoped fallback handlers.
#[derive(Debug, Deserialize)]
pub struct ProjectFallbackQuery {
    pub project_id: Uuid,
}

/// Query params for issue-scoped fallback handlers.
#[derive(Debug, Deserialize)]
pub struct IssueFallbackQuery {
    pub issue_id: Uuid,
}

/// Marker for fallback handlers that require no query parameters.
/// Used for User-scoped shapes where the user ID comes from auth context.
/// Analogous to `NoCreate` in `MutationBuilder`.
#[derive(Debug, Deserialize)]
pub struct NoQueryParams {}

// =============================================================================
// ShapeRoute
// =============================================================================

/// A shape route: router, shape metadata, and fallback URL.
pub struct ShapeRoute {
    pub router: axum::Router<AppState>,
    /// Type-erased shape metadata (table, params, url, ts_type_name).
    pub shape: &'static dyn ShapeExport,
    /// REST fallback URL, e.g. `"/fallback/projects"`.
    pub fallback_url: &'static str,
}

impl ShapeRoute {
    /// Create a shape route: the REST snapshot handler, type-erased.
    ///
    /// The fallback handler's extractor tuple must include `Query<Q>` (enforced by
    /// `HasQueryParams`), ensuring the handler accepts the correct scope
    /// parameters. Use `Query<NoQueryParams>` for handlers that don't need
    /// query parameters (e.g. User-scoped shapes).
    pub fn new<T, H, HT, Q>(
        shape: &'static ShapeDefinition<T>,
        fallback_url: &'static str,
        fallback_handler: H,
    ) -> Self
    where
        T: TS + Sync + Send + 'static,
        H: Handler<HT, AppState> + Clone + Send + 'static,
        HT: HasQueryParams<Q> + 'static,
    {
        let router = axum::Router::new().route(fallback_url, get(fallback_handler));

        Self {
            router,
            shape,
            fallback_url,
        }
    }
}
