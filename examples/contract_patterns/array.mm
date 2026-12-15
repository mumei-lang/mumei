atom read_at(values: [i64], i: i64) -> i64
requires: 0 <= i && i < len(values);
ensures: result == values[i];
body: values[i];
