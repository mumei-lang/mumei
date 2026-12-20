atom universal(x: i64) -> i64
  requires: true;
  ensures: result == x && forall(i, 0, 2, i >= 0);
  body: { x }

atom existential(x: i64) -> i64
  requires: true;
  ensures: result == x && exists(i, 0, 2, i >= 0);
  body: { x }
