effect Log;
effect AuditLog parent: Log;

atom is_nonzero(x: i64) -> bool
effects: [];
requires: true;
ensures: result == (x != 0);
body: x != 0;

atom audit_value(x: i64) -> bool
effects: [AuditLog];
requires: true;
ensures: result == (x != 0);
body: is_nonzero(x);

atom process_value(x: i64) -> bool
effects: [Log];
requires: true;
ensures: result == (x != 0);
body: audit_value(x);
