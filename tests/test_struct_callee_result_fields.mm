struct Inner { leaf: i64 }
struct CalleeResult { flat: i64, nested: Inner }
struct OtherInner { other: i64 }
struct CallerResult { total: i64, nested: OtherInner }

atom make(x: i64) -> CalleeResult
requires: true;
ensures: result.flat == x && result.nested.leaf == x;
body: CalleeResult { flat: x, nested: Inner { leaf: x } };

atom wrap(x: i64) -> CallerResult
requires: true;
ensures: result.total == x + x;
body: {
    let value = make(x);
    CallerResult { total: value.flat + value.nested.leaf, nested: OtherInner { other: 0 } }
};
