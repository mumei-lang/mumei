effect Audit;
effect Other;

atom publish(n: i64) -> i64
    requires: n >= 0;
    ensures: result == n;
    effects: [Audit];
    body: { perform Audit.write(n); n };

atom apply(f: atom_ref(i64) -> i64 with [Audit], x: i64) -> i64
    requires: x >= 0;
    ensures: result == x;
    contract(f): requires: arg0 >= 0, ensures: result == arg0;
    effects: [Audit];
    body: call(f, x);

atom run(x: i64) -> i64
    requires: x >= 0;
    ensures: result == x;
    effects: [Audit, Other];
    body: apply(atom_ref(publish), x);
