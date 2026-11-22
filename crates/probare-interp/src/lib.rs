//! Reference interpreter: the executable form of the semantics in spec
//! section 3, and the oracle that every other component is tested against.
//!
//! Gate 2 / module M3. It is small, readable, and a direct transcription of
//! the spec. It is also used to replay solver models: a `Refuted` outcome
//! requires a replay from the function entry state.

pub mod eval;
pub mod exec;
pub mod stateful;
pub mod value;

pub use eval::{eval_expr, Env, EvalContext};
pub use exec::{
    exec_block, exec_fn, replay_fn, replay_fn_with_fuel, ExecOutcome, ReplayOutcome,
    DEFAULT_REPLAY_FUEL,
};
pub use stateful::{
    eval_interleaving_race_free, ConcreteRefcountTable, ConcreteThreadAccess, ObjectLifecycle,
};
pub use value::Value;
