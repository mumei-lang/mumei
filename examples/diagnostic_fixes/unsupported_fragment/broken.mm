atom zero_residue(p: i64) -> i64
    requires: p > 0;
    ensures: ff_eq(result, 0, p);
    body: ff_zero(p);
