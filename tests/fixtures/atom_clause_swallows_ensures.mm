atom probe(x: i64) -> i64
    requires: x >= 0 // semicolon hidden;
    ensures: result == x + 2;
    body: { x + 1 }
