atom sum_prefix(values: [i64], n: i64) -> i64
requires: 0 <= n && n <= len(values);
ensures: result == sum(k, 0, n, values[k]);
body: {
    let acc = 0;
    let i = 0;
    while i < n
    invariant: 0 <= i && i <= n && acc == sum(k, 0, i, values[k])
    decreases: n - i
    {
        acc = acc + values[i];
        i = i + 1;
    };
    acc
};
