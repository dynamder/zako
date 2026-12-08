//! Registration helper for native primitives.

use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;

use crate::runtime::Runtime;

/// Register a primitive that captures the runtime.
///
/// `make` receives this primitive's own `Arc<Runtime>` clone: Steel requires
/// `'static` closures, so every registration needs independent ownership.
pub(crate) fn prim<F, A, R>(
    engine: &mut Engine,
    rt: &Arc<Runtime>,
    name: &'static str,
    make: impl FnOnce(Arc<Runtime>) -> F,
) where
    Engine: RegisterFn<F, A, R>,
{
    engine.register_fn(name, make(rt.clone()));
}
