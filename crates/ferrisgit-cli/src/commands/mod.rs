mod api;
mod auth;
mod issue;
mod mirror;
mod mr;
mod pipeline;
mod release;
mod repo;
mod schedule;
mod variable;
mod workflow;

use crate::cli::Command;
use crate::context::Context;
use crate::error::Result;

pub async fn run(context: &mut Context, command: Command) -> Result<()> {
    match command {
        Command::Login(args) => auth::login(context, args).await,
        Command::Logout(args) => auth::logout(context, args).await,
        Command::Auth(command) => auth::run(context, command).await,
        Command::Repo(command) => repo::run(context, command).await,
        Command::Issue(command) => issue::run(context, command).await,
        Command::Mr(command) => mr::run(context, command).await,
        Command::Pipeline(command) => pipeline::run(context, command).await,
        Command::Release(command) => release::run(context, command).await,
        Command::Schedule(command) => schedule::run(context, command).await,
        Command::Workflow(command) => workflow::run(context, command).await,
        Command::Mirror(command) => mirror::run(context, command).await,
        Command::Variable(command) => variable::run_variable(context, command).await,
        Command::Secret(command) => variable::run_secret(context, command).await,
        Command::Api(args) => api::run(context, args).await,
    }
}
