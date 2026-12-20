atom original(value: i64) -> i64
    requires: value >= 0 && value < 10;
    ensures: result == value;
    body: value;

atom renamed(input: i64) -> i64
    requires: ((input >= 0)) && input < 10;
    ensures: result == input;
    body: input;

atom stricter(value: i64) -> i64
    requires: value >= 1;
    ensures: result == value;
    body: value;

atom later_slot(unused: i64, value: i64) -> i64
    requires: value >= 0;
    ensures: result == value;
    body: value;

atom excluded(value: i64) -> i64
    requires assume: value >= 0;
    ensures: result >= 0;
    body: value;

atom arithmetic(value: i64) -> i64
    requires: value + 1 >= 0 && value != 17;
    ensures: true;
    body: value;

atom encoded(value: i64) -> i64
    requires: value >= 0;
    ensures: true;
    semantics: bitvec;
    body: value;

atom typed(value: i32) -> i32
    requires: value >= 0;
    ensures: true;
    body: value;
