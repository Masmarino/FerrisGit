//! The OpenAPI description of the REST API, served on `/api/openapi.json` and worked out from the code: the parameters,
//! the bodies and the answers of a route are those of its handler's signature, and the token scopes those of
//! `token_scopes`. [`ApiRouter`] stands in for axum's router so that a route can't be declared without its description.

mod describe;
mod document;

use std::convert::Infallible;

use axum::Router;
use axum::extract::Request;
use axum::http::Method;
use axum::response::IntoResponse;
use axum::routing::{MethodRouter, Route};
use schemars::JsonSchema;
use tower::{Layer, Service};

pub use describe::{Answer, Created, Described, Operation, RequestPart, Schemas};
pub use document::document;

use crate::state::AppState;

type Describe = Box<dyn Fn(&mut Operation, &mut Schemas) + Send + Sync>;

/// One method of one route.
pub struct Endpoint {
    method: Method,
    /// Where the handler lives, `ferrisgit_api::routes::labels::update`: the operation's id and tag come from it.
    handler: &'static str,
    summary: &'static str,
    /// The handler's signature, then what the route adds to it.
    describe: Vec<Describe>,
}

/// The methods of one path, as axum's `MethodRouter`.
pub struct Endpoints {
    router: MethodRouter<AppState>,
    endpoints: Vec<Endpoint>,
}

macro_rules! methods {
    ($($name:ident, $method:ident;)*) => {
        $(
            /// `summary` says in a few words what the route does, in the imperative.
            pub fn $name<H, M>(handler: H, summary: &'static str) -> Endpoints
            where
                H: Described<M>,
                M: 'static,
            {
                Endpoints {
                    router: MethodRouter::new(),
                    endpoints: Vec::new(),
                }
                .$name(handler, summary)
            }
        )*

        impl Endpoints {
            $(
                pub fn $name<H, M>(mut self, handler: H, summary: &'static str) -> Self
                where
                    H: Described<M>,
                    M: 'static,
                {
                    self.endpoints.push(Endpoint {
                        method: Method::$method,
                        handler: std::any::type_name::<H>(),
                        summary,
                        describe: vec![Box::new(H::describe)],
                    });
                    self.router = self.router.$name(handler);
                    self
                }
            )*
        }
    };
}

methods! {
    get, GET;
    post, POST;
    put, PUT;
    patch, PATCH;
    delete, DELETE;
}

/// What a signature can't say, about the method declared last: a `Body` or a `Response` may hold anything.
impl Endpoints {
    fn with(
        mut self,
        describe: impl Fn(&mut Operation, &mut Schemas) + Send + Sync + 'static,
    ) -> Self {
        if let Some(endpoint) = self.endpoints.last_mut() {
            endpoint.describe.push(Box::new(describe));
        }
        self
    }

    /// The request's body is a file of this type.
    pub fn takes_file(self, content_type: &'static str) -> Self {
        self.with(move |operation, _| operation.takes_file(content_type))
    }

    /// The request is a form with a file in its `field`.
    pub fn takes_form_file(self, field: &'static str) -> Self {
        self.with(move |operation, _| operation.takes_form_file(field))
    }

    /// The answer is a file of this type.
    pub fn answers_file(self, content_type: &'static str) -> Self {
        self.with(move |operation, _| operation.answers_file(content_type))
    }

    pub fn answers_json<T: JsonSchema>(self, status: u16) -> Self {
        self.with(move |operation, schemas| operation.answers_json::<T>(status, schemas))
    }

    pub fn answers_nothing(self) -> Self {
        self.with(|operation, _| operation.answers_nothing())
    }

    /// The handler reads the token of a runner from the headers by itself.
    pub fn with_runner_token(self) -> Self {
        self.with(|operation, _| operation.needs_runner_token())
    }

    /// The handler reads the token of a CI job from the headers by itself.
    pub fn with_job_token(self) -> Self {
        self.with(|operation, _| operation.needs_job_token())
    }

    pub fn layer<L>(mut self, layer: L) -> Self
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        self.router = self.router.layer(layer);
        self
    }
}

/// axum's `Router`, which also remembers what it serves.
#[derive(Default)]
pub struct ApiRouter {
    router: Router<AppState>,
    routes: Vec<(&'static str, Endpoint)>,
}

impl ApiRouter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn route(mut self, path: &'static str, endpoints: Endpoints) -> Self {
        self.router = self.router.route(path, endpoints.router);
        self.routes
            .extend(endpoints.endpoints.into_iter().map(|e| (path, e)));
        self
    }

    pub fn merge(mut self, other: ApiRouter) -> Self {
        self.router = self.router.merge(other.router);
        self.routes.extend(other.routes);
        self
    }

    pub fn layer<L>(mut self, layer: L) -> Self
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        self.router = self.router.layer(layer);
        self
    }

    pub fn into_router(self) -> Router<AppState> {
        self.router
    }

    /// Every route with its path below `/api`.
    pub fn into_routes(self) -> Vec<(&'static str, Endpoint)> {
        self.routes
    }
}
