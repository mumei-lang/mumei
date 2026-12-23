atom increment(x: i64) -> i64
  requires: true;
  ensures: result == x + 1;
  body: { x + 1 }
