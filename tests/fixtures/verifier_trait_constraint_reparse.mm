trait Nonnegative {
    fn choose(declared: Self where v >= 0) -> Self;
}

impl Nonnegative for i64 {
    fn choose(value: i64) -> i64 { value }
}

atom choose(value: i64) -> i64
    requires: true;
    ensures: true;
    body: { value };

atom use_choice(actual: i64) -> i64
    requires: actual == 0;
    ensures: true;
    body: { choose(actual) };
