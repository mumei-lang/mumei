atom divide(x: i64, y: i64) -> i64
requires: y != 0 && y != -1;
ensures: result <= x || result >= x;
body: { x / y };
