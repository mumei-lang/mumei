import "noreturn_ffi_alias_probe_externs.mm" as ffi;

atom qualified_abort_colons(x: i64) -> i64
    requires: true;
    ensures: result == x;
    body: {
        ffi::abort();
        x
    };
