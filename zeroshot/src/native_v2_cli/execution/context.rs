use std::ffi::OsString;

pub(crate) struct CliExecutionContext<'a, B> {
    pub(in crate::native_v2_cli) backend: &'a B,
    pub(in crate::native_v2_cli) environment: &'a dyn Fn(&str) -> Option<OsString>,
}

impl<'a, B> CliExecutionContext<'a, B> {
    pub(crate) const fn new(
        backend: &'a B,
        environment: &'a dyn Fn(&str) -> Option<OsString>,
    ) -> Self {
        Self {
            backend,
            environment,
        }
    }
}
