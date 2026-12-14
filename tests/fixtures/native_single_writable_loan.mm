atom loan_write(a: [i64]) -> i64
    requires: len(a) == 2;
    ensures: result == 7;
    body: { a[0] = 7; a[0] };

atom main() -> i64
    requires: true;
    ensures: result == 7;
    body: { let owned = [0, 9]; loan_write(owned) };
