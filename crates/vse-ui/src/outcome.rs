//! Uniform `update` return type for Iced sub-models.

use iced::Task;

/// The result of handling a message in a sub-model's `update`.
///
/// Separates asynchronous tasks ([`Outcome::Run`]) and reportable errors
/// ([`Outcome::Error`]) from domain events ([`Outcome::Event`]) that bubble up
/// to the parent. Sub-models that never emit domain events use the default
/// `Event = !`.
#[derive(Debug)]
pub enum Outcome<Message, Event = !, Error = eyre::Report> {
    /// Nothing further to do.
    None,
    /// Schedule an asynchronous task whose output routes back to this model.
    Run(Task<Message>),
    /// Emit a domain event for the parent to handle.
    Event(Event),
    /// Report an error to the parent.
    Error(Error),
}

impl<M: 'static + Send, E, Error> Outcome<M, E, Error> {
    /// Adds a task that has the same message type to the outcome, batching previously ran task, and passing through event
    pub fn batch(
        self,
        tasks: impl IntoIterator<Item = Task<M>>,
        mut message_event: impl FnMut(E) -> M,
    ) -> Outcome<M, E, Error> {
        match self {
            Self::None => Outcome::Run(Task::batch(tasks)),
            Self::Run(x) => Outcome::Run(Task::batch(tasks).chain(x)),
            Self::Event(e) => Outcome::Run(Task::batch(tasks).chain(Task::done(message_event(e)))),
            x @ Self::Error(_) => x,
        }
    }
}

impl<M, E, Error> Outcome<M, E, Error> {
    /// Maps the message type of [`Outcome::Run`], leaving other variants untouched.
    pub fn map_message<N>(self, f: impl FnMut(M) -> N + Send + 'static) -> Outcome<N, E, Error>
    where
        M: Send + 'static,
        N: Send + 'static,
    {
        match self {
            Self::None => Outcome::None,
            Self::Run(task) => Outcome::Run(task.map(f)),
            Self::Event(event) => Outcome::Event(event),
            Self::Error(error) => Outcome::Error(error),
        }
    }
    /// Maps the event type of [`Outcome::Event`], leaving other variants untouched.
    pub fn map_event<F>(self, f: impl FnOnce(E) -> F) -> Outcome<M, F, Error> {
        match self {
            Self::None => Outcome::None,
            Self::Run(t) => Outcome::Run(t),
            Self::Event(e) => Outcome::Event(f(e)),
            Self::Error(e) => Outcome::Error(e),
        }
    }

    /// Maps the error type of [`Outcome::Error`], leaving other variants untouched.
    pub fn map_error<F>(self, f: impl FnOnce(Error) -> F) -> Outcome<M, E, F> {
        match self {
            Self::None => Outcome::None,
            Self::Run(task) => Outcome::Run(task),
            Self::Event(event) => Outcome::Event(event),
            Self::Error(error) => Outcome::Error(f(error)),
        }
    }
}

impl<M, Error> Outcome<M, !, Error> {
    /// Adapts an eventless outcome (`Event = !`) to any parent event type `E`,
    /// useful when forwarding a child model's outcome directly through a parent:
    ///
    /// ```ignore
    /// Message::VideoPlayer(message) => self
    ///     .video_player
    ///     .update(message, ())
    ///     .map(Message::VideoPlayer)
    ///     .passthrough(),
    /// ```
    pub fn passthrough<E>(self) -> Outcome<M, E, Error> {
        match self {
            Self::None => Outcome::None,
            Self::Run(task) => Outcome::Run(task),
            Self::Error(error) => Outcome::Error(error),
        }
    }
}

/// Supports early-returning [`Outcome::None`], [`Outcome::Run`], and [`Outcome::Error`]
/// via `?`, yielding the inner domain event `E` to continue handling.
impl<M, E, Error> std::ops::Try for Outcome<M, E, Error> {
    type Output = E;
    type Residual = Outcome<M, !, Error>;

    fn from_output(event: E) -> Self {
        Self::Event(event)
    }

    fn branch(self) -> std::ops::ControlFlow<Self::Residual, Self::Output> {
        match self {
            Self::Event(event) => std::ops::ControlFlow::Continue(event),
            Self::None => std::ops::ControlFlow::Break(Outcome::None),
            Self::Run(task) => std::ops::ControlFlow::Break(Outcome::Run(task)),
            Self::Error(error) => std::ops::ControlFlow::Break(Outcome::Error(error)),
        }
    }
}

impl<M, E, Error> std::ops::Residual<E> for Outcome<M, !, Error> {
    type TryType = Outcome<M, E, Error>;
}

impl<M, E, Error, Err> std::ops::FromResidual<Outcome<M, !, Err>> for Outcome<M, E, Error>
where
    Err: Into<Error>,
{
    fn from_residual(residual: Outcome<M, !, Err>) -> Self {
        residual.map_error(Into::into).passthrough()
    }
}

/// Supports early-returning `Result<_, Err>` (where `Err: Into<Error>`) via `?`
/// as [`Outcome::Error`].
impl<M, E, Error, Err> std::ops::FromResidual<Result<!, Err>> for Outcome<M, E, Error>
where
    Err: Into<Error>,
{
    fn from_residual(Result::Err(error): Result<!, Err>) -> Self {
        Self::Error(error.into())
    }
}

/// Supports early-returning `Option<_>` via `?` as [`Outcome::None`].
impl<M, E, Error> std::ops::FromResidual<Option<!>> for Outcome<M, E, Error> {
    fn from_residual(_: Option<!>) -> Self {
        Self::None
    }
}
