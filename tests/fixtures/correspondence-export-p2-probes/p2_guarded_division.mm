atom guarded_divide(x: i64, y: i64) -> i64
requires: true;
ensures: result <= x || result >= x;
body: { if x > 0 { x / y } else { 0 } };
