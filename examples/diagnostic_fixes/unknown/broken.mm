atom identity(x: i64) -> i64
    requires: x > 0 && x < 0;
    ensures: result == x;
    body: x;

atom increment(x: i64) -> i64
    requires: x >= 0 && x < 100;
    ensures: result == x + 1;
    body: x;
