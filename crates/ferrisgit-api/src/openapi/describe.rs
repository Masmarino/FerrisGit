//! What each part of a handler's signature says of its route.

use std::collections::BTreeMap;
use std::future::Future;

use axum::Json;
use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::handler::Handler;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, NoContent, Response};
use schemars::generate::{SchemaGenerator, SchemaSettings};
use schemars::{JsonSchema, Schema};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth_middleware::{AdminUser, AuthUser, RunnerAuth};
use crate::error::ApiError;
use crate::request_language::RequestLanguage;
use crate::routes::auth::MaybeConnectInfo;
use crate::routes::mfa::StrictJson;
use crate::state::AppState;

/// The types met so far. A type may differ between what is read and what is written: a field with a default value can be
/// left out of a request, but is always in an answer.
pub struct Schemas {
    pub(super) requests: SchemaGenerator,
    pub(super) answers: SchemaGenerator,
}

impl Schemas {
    pub(super) fn new() -> Self {
        let settings = SchemaSettings::draft2020_12().with(|settings| {
            settings.definitions_path = "/components/schemas".into();
            settings.meta_schema = None;
        });
        Self {
            requests: settings.clone().for_deserialize().into_generator(),
            answers: settings.for_serialize().into_generator(),
        }
    }
}

/// Who may call a route.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Access {
    #[default]
    Anyone,
    /// A signed-in session, or an access token with the scopes `token_scopes` asks for.
    Account,
    Runner,
    Job,
}

#[derive(Default)]
pub struct Operation {
    pub(super) access: Vec<Access>,
    pub(super) admin: bool,
    /// The values taken from the path, in its order.
    pub(super) path: Vec<Schema>,
    /// An object whose properties are the parameters.
    pub(super) query: Option<Schema>,
    pub(super) body: Option<Value>,
    pub(super) answers: BTreeMap<u16, Value>,
}

fn file(content_type: &str) -> Value {
    json!({ content_type: { "schema": { "type": "string", "format": "binary" } } })
}

impl Operation {
    fn takes_json<T: JsonSchema>(&mut self, required: bool, schemas: &mut Schemas) {
        let schema = schemas.requests.subschema_for::<T>();
        self.body = Some(json!({
            "required": required,
            "content": { "application/json": { "schema": schema } },
        }));
    }

    pub(super) fn takes_file(&mut self, content_type: &str) {
        self.body = Some(json!({ "required": true, "content": file(content_type) }));
    }

    pub(super) fn takes_form_file(&mut self, field: &str) {
        self.body = Some(json!({
            "required": true,
            "content": { "multipart/form-data": { "schema": {
                "type": "object",
                "properties": { field: { "type": "string", "format": "binary" } },
                "required": [field],
            } } },
        }));
    }

    fn answers(&mut self, status: u16, content: Option<Value>) {
        let reason = StatusCode::from_u16(status)
            .ok()
            .and_then(|status| status.canonical_reason())
            .unwrap_or_default();
        let mut answer = json!({ "description": reason });
        if let Some(content) = content {
            answer["content"] = content;
        }
        self.answers.insert(status, answer);
    }

    pub(super) fn answers_json<T: JsonSchema>(&mut self, status: u16, schemas: &mut Schemas) {
        let schema = schemas.answers.subschema_for::<T>();
        self.answers(
            status,
            Some(json!({ "application/json": { "schema": schema } })),
        );
    }

    pub(super) fn answers_file(&mut self, content_type: &str) {
        self.answers(200, Some(file(content_type)));
    }

    pub(super) fn answers_nothing(&mut self) {
        self.answers(204, None);
    }

    pub(super) fn needs_job_token(&mut self) {
        self.access.push(Access::Job);
    }

    pub(super) fn needs_runner_token(&mut self) {
        self.access.push(Access::Runner);
    }
}

/// An extractor. Nothing to say by default, for those that only read the server's own state.
pub trait RequestPart {
    fn describe(_operation: &mut Operation, _schemas: &mut Schemas) {}
}

impl RequestPart for State<AppState> {}
impl RequestPart for MaybeConnectInfo {}
impl RequestPart for RequestLanguage {}
/// `Endpoints` says which of them count.
impl RequestPart for HeaderMap {}
/// `Endpoints` says what they hold.
impl RequestPart for Body {}
impl RequestPart for Multipart {}

impl RequestPart for AuthUser {
    fn describe(operation: &mut Operation, _schemas: &mut Schemas) {
        operation.access.push(Access::Account);
    }
}

impl RequestPart for AdminUser {
    fn describe(operation: &mut Operation, _schemas: &mut Schemas) {
        operation.access.push(Access::Account);
        operation.admin = true;
    }
}

impl RequestPart for RunnerAuth {
    fn describe(operation: &mut Operation, _schemas: &mut Schemas) {
        operation.needs_runner_token();
    }
}

impl<T: JsonSchema> RequestPart for Query<T> {
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        operation.query = Some(T::json_schema(&mut schemas.requests));
    }
}

impl<T: JsonSchema> RequestPart for Json<T> {
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        operation.takes_json::<T>(true, schemas);
    }
}

impl<T: JsonSchema> RequestPart for Option<Json<T>> {
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        operation.takes_json::<T>(false, schemas);
    }
}

impl<T: JsonSchema> RequestPart for StrictJson<T> {
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        operation.takes_json::<T>(true, schemas);
    }
}

/// A single value of a path. Its name is in the route's template.
trait PathValue: JsonSchema {}
impl PathValue for Uuid {}
impl PathValue for String {}
impl PathValue for i32 {}

macro_rules! path_parts {
    ($path:ty, $($value:ident),+) => {
        impl<$($value: PathValue),+> RequestPart for Path<$path> {
            fn describe(operation: &mut Operation, schemas: &mut Schemas) {
                $(operation.path.push($value::json_schema(&mut schemas.requests));)+
            }
        }
    };
}
path_parts!((A, B), A, B);
path_parts!((A, B, C), A, B, C);
path_parts!((A, B, C, D), A, B, C, D);

macro_rules! single_path_parts {
    ($($value:ty),+) => {
        $(impl RequestPart for Path<$value> {
            fn describe(operation: &mut Operation, schemas: &mut Schemas) {
                operation.path.push(<$value>::json_schema(&mut schemas.requests));
            }
        })+
    };
}
single_path_parts!(Uuid, String);

/// What a handler returns. `StatusCode` isn't one: its value is only known at run time, so a handler says `NoContent` or
/// [`Created`] instead.
pub trait Answer {
    fn describe(operation: &mut Operation, schemas: &mut Schemas);
}

impl<T: JsonSchema> Answer for Json<T> {
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        operation.answers_json::<T>(200, schemas);
    }
}

/// JSON with headers beside it.
impl<T: JsonSchema> Answer for (HeaderMap, Json<T>) {
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        operation.answers_json::<T>(200, schemas);
    }
}

/// A 201 with what was created.
pub struct Created<T>(pub T);

impl<T: Serialize> IntoResponse for Created<T> {
    fn into_response(self) -> Response {
        (StatusCode::CREATED, Json(self.0)).into_response()
    }
}

impl<T: JsonSchema> Answer for Created<T> {
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        operation.answers_json::<T>(201, schemas);
    }
}

impl Answer for NoContent {
    fn describe(operation: &mut Operation, _schemas: &mut Schemas) {
        operation.answers_nothing();
    }
}

/// A 200 without a body.
impl Answer for () {
    fn describe(operation: &mut Operation, _schemas: &mut Schemas) {
        operation.answers(200, None);
    }
}

/// `Endpoints` says what it holds; a test checks that it does.
impl Answer for Response {
    fn describe(_operation: &mut Operation, _schemas: &mut Schemas) {}
}

/// The errors are the same for every route.
impl<T: Answer> Answer for Result<T, ApiError> {
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        T::describe(operation, schemas);
    }
}

/// A handler whose signature describes its route.
pub trait Described<M>: Handler<M, AppState> {
    fn describe(operation: &mut Operation, schemas: &mut Schemas);
}

impl<F, Fut, Res> Described<((),)> for F
where
    F: FnOnce() -> Fut + Handler<((),), AppState>,
    Fut: Future<Output = Res>,
    Res: Answer,
{
    fn describe(operation: &mut Operation, schemas: &mut Schemas) {
        Res::describe(operation, schemas);
    }
}

macro_rules! described {
    ($($part:ident),+) => {
        impl<F, Fut, Res, M, $($part),+> Described<(M, $($part,)+)> for F
        where
            F: FnOnce($($part),+) -> Fut + Handler<(M, $($part,)+), AppState>,
            Fut: Future<Output = Res>,
            Res: Answer,
            $($part: RequestPart,)+
        {
            fn describe(operation: &mut Operation, schemas: &mut Schemas) {
                $($part::describe(operation, schemas);)+
                Res::describe(operation, schemas);
            }
        }
    };
}
described!(A);
described!(A, B);
described!(A, B, C);
described!(A, B, C, D);
described!(A, B, C, D, E);
described!(A, B, C, D, E, G);
