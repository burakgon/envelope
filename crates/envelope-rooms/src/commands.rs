//! The engine's commands as the routes run them. `envelope-api` has them;
//! tests add slow ones and broken ones.

use async_trait::async_trait;
use envelope_api::{CallError, Reply};
use envelope_core::Engine;
use envelope_core::ai::{AiEvent, AiTask};
use envelope_core::model::Account;
use envelope_core::oauth::{Provider, SignIn};
use envelope_core::shared::SharedMailbox;

#[async_trait]
pub(crate) trait Commands: Send + Sync + 'static {
    async fn call(&self, engine: &Engine, command: &str, args: &str) -> Result<Reply, CallError>;

    fn only_reads(&self, command: &str) -> bool;

    /// Works on a thread of the server's from beginning to end, whoever still
    /// waits for it. The others wait for servers and files in between.
    fn has_a_thread(&self, command: &str) -> bool;

    async fn ai_run(
        &self,
        engine: &Engine,
        task: AiTask,
        on_event: Box<dyn Fn(AiEvent) + Send + Sync>,
    ) -> Result<String, CallError>;

    /// The provider's page for a new account, or for a mailbox that is shared
    /// with one, which comes back to `redirect`.
    fn begin_sign_in(
        &self,
        engine: &Engine,
        provider: Provider,
        redirect: &str,
        hint: Option<&str>,
        mailbox: Option<SharedMailbox>,
    ) -> envelope_core::Result<SignIn>;

    async fn finish_sign_in(
        &self,
        engine: &Engine,
        sign_in: SignIn,
        code: &str,
    ) -> Result<Account, CallError>;
}

pub(crate) struct Api;

#[async_trait]
impl Commands for Api {
    async fn call(&self, engine: &Engine, command: &str, args: &str) -> Result<Reply, CallError> {
        envelope_api::call(engine, command, args).await
    }

    fn only_reads(&self, command: &str) -> bool {
        envelope_api::only_reads(command)
    }

    fn has_a_thread(&self, command: &str) -> bool {
        envelope_api::is_quick(command)
    }

    async fn ai_run(
        &self,
        engine: &Engine,
        task: AiTask,
        on_event: Box<dyn Fn(AiEvent) + Send + Sync>,
    ) -> Result<String, CallError> {
        envelope_api::ai_run(engine, task, on_event).await
    }

    fn begin_sign_in(
        &self,
        engine: &Engine,
        provider: Provider,
        redirect: &str,
        hint: Option<&str>,
        mailbox: Option<SharedMailbox>,
    ) -> envelope_core::Result<SignIn> {
        engine.begin_sign_in(provider, redirect, hint, mailbox)
    }

    async fn finish_sign_in(
        &self,
        engine: &Engine,
        sign_in: SignIn,
        code: &str,
    ) -> Result<Account, CallError> {
        Ok(engine.own(engine.finish_sign_in(sign_in, code)).await?)
    }
}
