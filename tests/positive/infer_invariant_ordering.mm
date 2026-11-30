atom probe_ord(n: i64) -> i64
requires: n >= 0;
ensures: result >= 0;
body: {
    let a = 0;
    let x = 0;
    while x < n invariant: infer decreases: n - x {
        a = a + x;
        x = x + 1;
    };
    a
};
