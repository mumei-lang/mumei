//! Exact, fail-closed signed-canonical re-encoding for the machine-TV BV
//! vocabulary.
//!
//! A BV term `t` of width `w` is represented by an Int `S(t)` in
//! `[-2^(w-1), 2^(w-1))`, equal to the signed two's-complement value of `t`.
//! The conversion helpers are:
//!
//! * `wrap(v,w) = v - 2^w * div(v + 2^(w-1), 2^w)`;
//! * `to_u(a,w) = ite(a < 0, a + 2^w, a)`;
//! * `from_u(v,w) = ite(v >= 2^(w-1), v - 2^w, v)`.
//!
//! The accepted vocabulary is Boolean constants, and/or/not/implies/ite/
//! equality, zero-arity uninterpreted Boolean and BV constants, and the
//! explicitly handled BV operators, including n-ary `concat`, bitwise
//! complement/negation, and unsigned division/remainder. BV inputs are
//! limited to 128 bits. Addition, subtraction, and multiplication wrap at
//! their result width; signed comparisons use canonical signed values and
//! unsigned comparisons use `to_u`. Shifts require literal amounts, and
//! unsupported sorts or operators fail closed as Unknown. Encoding memoizes
//! ASTs and rejects depth above 512 or more than 20,000 distinct input nodes.
//!
//! Z3 Int division by a positive divisor is floor division with nonnegative
//! remainder. Signed division therefore uses a separate truncation-toward-zero
//! formula, then wraps its result; this also models `INT_MIN / -1`. A zero
//! divisor follows SMT-LIB's signed-BV result (`-1` for nonnegative dividends,
//! `1` for negative dividends), wrapped for the one-bit case. Truncation
//! toward zero is
//! `ite(a >= 0, ite(b > 0, a div b, -(a div -b)), ite(b > 0, -((-a) div b), (-a) div (-b)))`.
//! Thus `bvsdiv(a,b) = ite(b = 0, ite(a < 0, 1, -1), wrap(tdiv(a,b),w))`.
//! Logical shifts operate on `to_u`; arithmetic right shift uses floor
//! division. `bit_i(x) = (to_u(x,w) div 2^i) mod 2`; literal extraction takes
//! `(to_u(a) mod 2^(hi+1)) div 2^lo` and applies `from_u`.
//!
//! For n-ary `concat(a_1, ..., a_n)`, children are read left-to-right from
//! most-significant to least-significant:
//! `S(concat(a_1..a_n)) = from_u(Σ to_u(a_k,w_k)·2^(w_{k+1}+…+w_n), Σw)`.
//!
//! Bitwise operations use arithmetic over `to_u` and `bit_i`. For two
//! symbolic operands, fresh 0/1 Int bits are constrained to reconstruct each
//! operand and the result. These are functional definitions, so they add no
//! restriction to any BV input assignment. Every input BV constant has an
//! explicit signed-range constraint.
//!
//! The divisor sweep only substitutes a term for an earlier same-width term
//! after a fresh, assumption-free exact encoding proves their inequality
//! unsatisfiable. Each replacement is thus a global equality and preserves
//! every query valuation. Only rewritten assertions are encoded, avoiding
//! side constraints for eliminated subterms. For Sat confirmation, original
//! zero-arity BV/Bool constants absent from the Int model are assigned zero or
//! false; all original assertions are then simplified and must be literal
//! `true`, otherwise the result is Unknown.
//!
//! The z3 0.12 wrapper does not expose the raw context pointer required by
//! `Z3_get_decl_int_parameter`. Extract indices are read from the canonical
//! AST rendering instead; an unrecognized rendering is unsupported, never
//! guessed. Extension amounts are derived from the input and result widths.

use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use z3::{
    ast::{Ast, Bool, Dynamic, Int, BV},
    Context, Params, SatResult, Solver, SortKind,
};
use z3_sys::DeclKind;

const MAX_RECURSION_DEPTH: usize = 512;
const MAX_DISTINCT_NODES: usize = 20_000;
const MAX_BV_WIDTH: u32 = 128;
const MAX_SWEEP_TERMS: usize = 16;

#[derive(Clone)]
enum Encoded<'ctx> {
    Bool(Bool<'ctx>),
    BitVector { value: Int<'ctx>, width: u32 },
}

struct Encoder<'ctx> {
    context: &'ctx Context,
    memo: HashMap<Dynamic<'ctx>, Encoded<'ctx>>,
    variables: HashMap<Dynamic<'ctx>, Encoded<'ctx>>,
    side_constraints: Vec<Bool<'ctx>>,
    nodes_seen: HashSet<Dynamic<'ctx>>,
    fresh_index: usize,
}

impl<'ctx> Encoder<'ctx> {
    fn new(context: &'ctx Context) -> Self {
        Self {
            context,
            memo: HashMap::new(),
            variables: HashMap::new(),
            side_constraints: Vec::new(),
            nodes_seen: HashSet::new(),
            fresh_index: 0,
        }
    }

    fn encode(
        &mut self,
        expression: &Dynamic<'ctx>,
        depth: usize,
    ) -> Result<Encoded<'ctx>, Unsupported> {
        if depth > MAX_RECURSION_DEPTH {
            return Err(Unsupported);
        }
        if let Some(encoded) = self.memo.get(expression) {
            return Ok(encoded.clone());
        }
        if self.nodes_seen.insert(expression.clone()) && self.nodes_seen.len() > MAX_DISTINCT_NODES
        {
            return Err(Unsupported);
        }
        if !expression.is_app() {
            return Err(Unsupported);
        }

        let kind = expression.decl().kind();
        let encoded = if kind == DeclKind::ITE {
            self.encode_ite(expression, depth)?
        } else {
            match expression.sort_kind() {
                SortKind::Bool => self.encode_bool(expression, kind, depth)?,
                SortKind::BV => self.encode_bv(expression, kind, depth)?,
                _ => return Err(Unsupported),
            }
        };
        self.memo.insert(expression.clone(), encoded.clone());
        Ok(encoded)
    }

    fn encode_ite(
        &mut self,
        expression: &Dynamic<'ctx>,
        depth: usize,
    ) -> Result<Encoded<'ctx>, Unsupported> {
        let children = expression.children();
        if children.len() != 3 {
            return Err(Unsupported);
        }
        let condition = self.encode_bool_child(&children[0], depth + 1)?;
        match (
            self.encode(&children[1], depth + 1)?,
            self.encode(&children[2], depth + 1)?,
        ) {
            (Encoded::Bool(then_value), Encoded::Bool(else_value)) => {
                Ok(Encoded::Bool(condition.ite(&then_value, &else_value)))
            }
            (
                Encoded::BitVector {
                    value: then_value,
                    width: then_width,
                },
                Encoded::BitVector {
                    value: else_value,
                    width: else_width,
                },
            ) if then_width == else_width => Ok(Encoded::BitVector {
                value: condition.ite(&then_value, &else_value),
                width: then_width,
            }),
            _ => Err(Unsupported),
        }
    }

    fn encode_bool(
        &mut self,
        expression: &Dynamic<'ctx>,
        kind: DeclKind,
        depth: usize,
    ) -> Result<Encoded<'ctx>, Unsupported> {
        let children = expression.children();
        let value = match kind {
            DeclKind::TRUE => Bool::from_bool(self.context, true),
            DeclKind::FALSE => Bool::from_bool(self.context, false),
            DeclKind::UNINTERPRETED if children.is_empty() => {
                if let Some(Encoded::Bool(variable)) = self.variables.get(expression) {
                    variable.clone()
                } else {
                    let variable = Bool::fresh_const(self.context, "machine_tv_int_bool");
                    self.variables
                        .insert(expression.clone(), Encoded::Bool(variable.clone()));
                    variable
                }
            }
            DeclKind::AND | DeclKind::OR => {
                let arguments = children
                    .iter()
                    .map(|child| self.encode_bool_child(child, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                let references = arguments.iter().collect::<Vec<_>>();
                if kind == DeclKind::AND {
                    Bool::and(self.context, &references)
                } else {
                    Bool::or(self.context, &references)
                }
            }
            DeclKind::NOT if children.len() == 1 => {
                self.encode_bool_child(&children[0], depth + 1)?.not()
            }
            DeclKind::IMPLIES if children.len() == 2 => {
                let left = self.encode_bool_child(&children[0], depth + 1)?;
                let right = self.encode_bool_child(&children[1], depth + 1)?;
                left.implies(&right)
            }
            DeclKind::EQ if children.len() == 2 => {
                match (
                    self.encode(&children[0], depth + 1)?,
                    self.encode(&children[1], depth + 1)?,
                ) {
                    (Encoded::Bool(left), Encoded::Bool(right)) => left._eq(&right),
                    (
                        Encoded::BitVector {
                            value: left,
                            width: left_width,
                        },
                        Encoded::BitVector {
                            value: right,
                            width: right_width,
                        },
                    ) if left_width == right_width => left._eq(&right),
                    _ => return Err(Unsupported),
                }
            }
            DeclKind::SLT
            | DeclKind::SLEQ
            | DeclKind::SGT
            | DeclKind::SGEQ
            | DeclKind::ULT
            | DeclKind::ULEQ
            | DeclKind::UGT
            | DeclKind::UGEQ
                if children.len() == 2 =>
            {
                let (left, width) = self.encode_bv_child(&children[0], depth + 1)?;
                let (right, right_width) = self.encode_bv_child(&children[1], depth + 1)?;
                if width != right_width {
                    return Err(Unsupported);
                }
                let (left, right) = if matches!(
                    kind,
                    DeclKind::ULT | DeclKind::ULEQ | DeclKind::UGT | DeclKind::UGEQ
                ) {
                    (
                        to_u(self.context, &left, width),
                        to_u(self.context, &right, width),
                    )
                } else {
                    (left, right)
                };
                match kind {
                    DeclKind::SLT | DeclKind::ULT => left.lt(&right),
                    DeclKind::SLEQ | DeclKind::ULEQ => left.le(&right),
                    DeclKind::SGT | DeclKind::UGT => left.gt(&right),
                    DeclKind::SGEQ | DeclKind::UGEQ => left.ge(&right),
                    _ => unreachable!(),
                }
            }
            _ => return Err(Unsupported),
        };
        Ok(Encoded::Bool(value))
    }

    fn encode_bv(
        &mut self,
        expression: &Dynamic<'ctx>,
        kind: DeclKind,
        depth: usize,
    ) -> Result<Encoded<'ctx>, Unsupported> {
        let width = expression.as_bv().ok_or(Unsupported)?.get_size();
        if width == 0 || width > MAX_BV_WIDTH {
            return Err(Unsupported);
        }
        let children = expression.children();
        let value = match kind {
            DeclKind::BNUM | DeclKind::BIT0 | DeclKind::BIT1 => {
                let numeral = expression.as_bv().ok_or(Unsupported)?;
                let unsigned = unsigned_bv_numeral(&numeral)?;
                from_u(self.context, &unsigned, width)
            }
            DeclKind::UNINTERPRETED if children.is_empty() => {
                if let Some(Encoded::BitVector {
                    value,
                    width: previous_width,
                }) = self.variables.get(expression)
                {
                    if *previous_width != width {
                        return Err(Unsupported);
                    }
                    return Ok(Encoded::BitVector {
                        value: value.clone(),
                        width,
                    });
                }
                let variable = Int::fresh_const(self.context, "machine_tv_int_bv");
                let half = power_of_two(self.context, width - 1);
                let minimum = half.unary_minus();
                let lower = variable.ge(&minimum);
                let upper = variable.lt(&half);
                self.side_constraints
                    .push(Bool::and(self.context, &[&lower, &upper]));
                let encoded = Encoded::BitVector {
                    value: variable,
                    width,
                };
                self.variables.insert(expression.clone(), encoded.clone());
                return Ok(encoded);
            }
            DeclKind::BADD | DeclKind::BMUL if children.len() >= 2 => {
                let arguments = children
                    .iter()
                    .map(|child| self.encode_bv_child(child, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                if arguments.iter().any(|(_, arg_width)| *arg_width != width) {
                    return Err(Unsupported);
                }
                let values = arguments.iter().map(|(value, _)| value).collect::<Vec<_>>();
                let result = if kind == DeclKind::BADD {
                    Int::add(self.context, &values)
                } else {
                    Int::mul(self.context, &values)
                };
                wrap(self.context, &result, width)
            }
            DeclKind::BSUB if children.len() == 2 => {
                let (left, left_width) = self.encode_bv_child(&children[0], depth + 1)?;
                let (right, right_width) = self.encode_bv_child(&children[1], depth + 1)?;
                if left_width != width || right_width != width {
                    return Err(Unsupported);
                }
                let difference = Int::sub(self.context, &[&left, &right]);
                wrap(self.context, &difference, width)
            }
            DeclKind::BSDIV | DeclKind::BSDIV_I if children.len() == 2 => {
                let (dividend, dividend_width) = self.encode_bv_child(&children[0], depth + 1)?;
                let (divisor, divisor_width) = self.encode_bv_child(&children[1], depth + 1)?;
                if dividend_width != width || divisor_width != width {
                    return Err(Unsupported);
                }
                let zero = Int::from_i64(self.context, 0);
                let one = Int::from_i64(self.context, 1);
                let minus_one = Int::from_i64(self.context, -1);
                let divisor_is_zero = divisor._eq(&zero);
                let zero_division_result = dividend.lt(&zero).ite(&one, &minus_one);
                let zero_division_result = wrap(self.context, &zero_division_result, width);
                let quotient = truncating_division(self.context, &dividend, &divisor);
                let quotient = wrap(self.context, &quotient, width);
                divisor_is_zero.ite(&zero_division_result, &quotient)
            }
            DeclKind::BSHL | DeclKind::BLSHR | DeclKind::BASHR if children.len() == 2 => {
                let (value, value_width) = self.encode_bv_child(&children[0], depth + 1)?;
                if value_width != width {
                    return Err(Unsupported);
                }
                let shift_ast = children[1].as_bv().ok_or(Unsupported)?.simplify();
                let amount = small_shift_amount(&shift_ast, width)?;
                match kind {
                    DeclKind::BSHL => match amount {
                        Some(amount) => {
                            let factor = power_of_two(self.context, amount);
                            let product = Int::mul(self.context, &[&value, &factor]);
                            wrap(self.context, &product, width)
                        }
                        None => Int::from_i64(self.context, 0),
                    },
                    DeclKind::BLSHR => match amount {
                        Some(0) => value,
                        Some(amount) => {
                            let divisor = power_of_two(self.context, amount);
                            to_u(self.context, &value, width).div(&divisor)
                        }
                        None => Int::from_i64(self.context, 0),
                    },
                    DeclKind::BASHR => {
                        let amount = amount.unwrap_or(width - 1);
                        value.div(&power_of_two(self.context, amount))
                    }
                    _ => unreachable!(),
                }
            }
            DeclKind::EXTRACT if children.len() == 1 => {
                let (value, child_width) = self.encode_bv_child(&children[0], depth + 1)?;
                let (high, low) = extract_indices(expression).ok_or(Unsupported)?;
                if high < low || high >= child_width || high - low + 1 != width {
                    return Err(Unsupported);
                }
                let upper_modulus = power_of_two(self.context, high + 1);
                let lower_divisor = power_of_two(self.context, low);
                let slice = to_u(self.context, &value, child_width)
                    .modulo(&upper_modulus)
                    .div(&lower_divisor);
                from_u(self.context, &slice, width)
            }
            DeclKind::ZERO_EXT | DeclKind::SIGN_EXT if children.len() == 1 => {
                let (value, child_width) = self.encode_bv_child(&children[0], depth + 1)?;
                if child_width > width {
                    return Err(Unsupported);
                }
                if kind == DeclKind::SIGN_EXT || child_width == width {
                    value
                } else {
                    to_u(self.context, &value, child_width)
                }
            }
            DeclKind::CONCAT if children.len() >= 2 => {
                let arguments = children
                    .iter()
                    .map(|child| self.encode_bv_child(child, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                let combined_width =
                    arguments.iter().try_fold(0u32, |total, (_, child_width)| {
                        total.checked_add(*child_width).ok_or(Unsupported)
                    })?;
                if combined_width != width || combined_width > MAX_BV_WIDTH {
                    return Err(Unsupported);
                }

                let mut suffix_width = 0u32;
                let mut terms = Vec::with_capacity(arguments.len());
                for (value, child_width) in arguments.iter().rev() {
                    let unsigned = to_u(self.context, value, *child_width);
                    let term = if suffix_width == 0 {
                        unsigned
                    } else {
                        let factor = power_of_two(self.context, suffix_width);
                        Int::mul(self.context, &[&unsigned, &factor])
                    };
                    terms.push(term);
                    suffix_width = suffix_width.checked_add(*child_width).ok_or(Unsupported)?;
                }
                terms.reverse();
                let references = terms.iter().collect::<Vec<_>>();
                let unsigned = Int::add(self.context, &references);
                from_u(self.context, &unsigned, width)
            }
            DeclKind::BAND | DeclKind::BOR | DeclKind::BXOR if children.len() == 2 => {
                let left = self.encode_bv_child(&children[0], depth + 1)?;
                let right = self.encode_bv_child(&children[1], depth + 1)?;
                if left.1 != width || right.1 != width {
                    return Err(Unsupported);
                }
                self.encode_bitwise(kind, &children[0], &children[1], left.0, right.0, width)?
            }
            DeclKind::BNOT if children.len() == 1 => {
                let (value, child_width) = self.encode_bv_child(&children[0], depth + 1)?;
                if child_width != width {
                    return Err(Unsupported);
                }
                // Two's-complement bitwise complement is exactly `-x - 1` on
                // the canonical signed representatives; the wrap is the
                // identity here but keeps the invariant explicit.
                let negated = value.unary_minus();
                let one = Int::from_i64(self.context, 1);
                let minus = Int::sub(self.context, &[&negated, &one]);
                wrap(self.context, &minus, width)
            }
            DeclKind::BNEG if children.len() == 1 => {
                let (value, child_width) = self.encode_bv_child(&children[0], depth + 1)?;
                if child_width != width {
                    return Err(Unsupported);
                }
                let negated = value.unary_minus();
                wrap(self.context, &negated, width)
            }
            DeclKind::BUDIV | DeclKind::BUDIV_I | DeclKind::BUREM | DeclKind::BUREM_I
                if children.len() == 2 =>
            {
                let (dividend, dividend_width) = self.encode_bv_child(&children[0], depth + 1)?;
                let (divisor, divisor_width) = self.encode_bv_child(&children[1], depth + 1)?;
                if dividend_width != width || divisor_width != width {
                    return Err(Unsupported);
                }
                // Unsigned division/remainder operate on the canonical
                // unsigned representatives; the dividend and divisor are
                // nonnegative, so Z3 floor division/modulo is exact.
                let unsigned_dividend = to_u(self.context, &dividend, width);
                let unsigned_divisor = to_u(self.context, &divisor, width);
                let zero = Int::from_i64(self.context, 0);
                let divisor_is_zero = unsigned_divisor._eq(&zero);
                let is_div = matches!(kind, DeclKind::BUDIV | DeclKind::BUDIV_I);
                let nonzero_result = if is_div {
                    unsigned_dividend.div(&unsigned_divisor)
                } else {
                    unsigned_dividend.modulo(&unsigned_divisor)
                };
                // SMT-LIB division-by-zero semantics: `bvudiv x 0` is all
                // ones (2^w - 1), `bvurem x 0` is the dividend. The zero
                // branch values are unsigned representatives converted with
                // the same `from_u` as the nonzero branch.
                let zero_result = if is_div {
                    let modulus = power_of_two(self.context, width);
                    Int::sub(self.context, &[&modulus, &Int::from_i64(self.context, 1)])
                } else {
                    unsigned_dividend.clone()
                };
                let unsigned_result = divisor_is_zero.ite(&zero_result, &nonzero_result);
                from_u(self.context, &unsigned_result, width)
            }
            _ => return Err(Unsupported),
        };
        Ok(Encoded::BitVector { value, width })
    }

    fn encode_bitwise(
        &mut self,
        kind: DeclKind,
        left_ast: &Dynamic<'ctx>,
        right_ast: &Dynamic<'ctx>,
        left: Int<'ctx>,
        right: Int<'ctx>,
        width: u32,
    ) -> Result<Int<'ctx>, Unsupported> {
        if left_ast == right_ast {
            // x & x = x and x | x = x, but x ^ x = 0.
            if kind == DeclKind::BXOR {
                return Ok(Int::from_i64(self.context, 0));
            }
            return Ok(left);
        }
        let left_literal = simplified_bv_numeral(left_ast)?;
        let right_literal = simplified_bv_numeral(right_ast)?;
        if let Some(constant) = left_literal {
            return self.bitwise_with_constant(kind, &right, &constant, width);
        }
        if let Some(constant) = right_literal {
            return self.bitwise_with_constant(kind, &left, &constant, width);
        }

        let left_bits = self.fresh_bits(&left, width);
        let right_bits = self.fresh_bits(&right, width);
        let zero = Int::from_i64(self.context, 0);
        let mut result_bits = Vec::with_capacity(width as usize);
        for (left_bit, right_bit) in left_bits.iter().zip(&right_bits) {
            let left_one = left_bit._eq(&Int::from_i64(self.context, 1));
            let right_one = right_bit._eq(&Int::from_i64(self.context, 1));
            let set = if kind == DeclKind::BAND {
                Bool::and(self.context, &[&left_one, &right_one])
            } else if kind == DeclKind::BXOR {
                // xor of 0/1 bits is exactly the inequality of the bits.
                left_one._eq(&right_one).not()
            } else {
                Bool::or(self.context, &[&left_one, &right_one])
            };
            let weight = power_of_two(self.context, result_bits.len() as u32);
            result_bits.push(set.ite(&weight, &zero));
        }
        let unsigned = Int::add(self.context, &result_bits.iter().collect::<Vec<_>>());
        Ok(from_u(self.context, &unsigned, width))
    }

    fn bitwise_with_constant(
        &self,
        kind: DeclKind,
        value: &Int<'ctx>,
        constant: &str,
        width: u32,
    ) -> Result<Int<'ctx>, Unsupported> {
        let unsigned = to_u(self.context, value, width);
        let one = Int::from_i64(self.context, 1);
        let mut terms = Vec::with_capacity(width as usize);
        for index in 0..width {
            let bit = bit_i(self.context, value, width, index);
            let weight = power_of_two(self.context, index);
            if numeral_bit_is_set(constant, index) {
                let term = if kind == DeclKind::BAND {
                    Int::mul(self.context, &[&bit, &weight])
                } else {
                    // BOR and XOR alike: where the constant bit is set the
                    // result bit is forced to 1 (BOR) or flipped (XOR); the
                    // flipped contribution is `1 - bit`, and the BOR case
                    // re-adds the operand below, so both need `1 - bit` here
                    // only for XOR. BOR adds the whole operand separately.
                    let missing = Int::sub(self.context, &[&one, &bit]);
                    Int::mul(self.context, &[&missing, &weight])
                };
                terms.push(term);
            } else if kind == DeclKind::BXOR {
                // Where the constant bit is clear the result bit equals the
                // operand bit; add its contribution at this position.
                terms.push(Int::mul(self.context, &[&bit, &weight]));
            }
        }
        if kind == DeclKind::BOR {
            terms.push(unsigned);
        }
        if matches!(kind, DeclKind::BAND | DeclKind::BOR | DeclKind::BXOR) {
            let result = if terms.is_empty() {
                Int::from_i64(self.context, 0)
            } else {
                Int::add(self.context, &terms.iter().collect::<Vec<_>>())
            };
            Ok(from_u(self.context, &result, width))
        } else {
            Err(Unsupported)
        }
    }

    fn fresh_bits(&mut self, value: &Int<'ctx>, width: u32) -> Vec<Int<'ctx>> {
        let bits = (0..width)
            .map(|_| {
                let name = format!("machine_tv_int_bit_{}", self.fresh_index);
                self.fresh_index += 1;
                Int::fresh_const(self.context, &name)
            })
            .collect::<Vec<_>>();
        let zero = Int::from_i64(self.context, 0);
        let one = Int::from_i64(self.context, 1);
        for bit in &bits {
            let is_zero = bit._eq(&zero);
            let is_one = bit._eq(&one);
            self.side_constraints
                .push(Bool::or(self.context, &[&is_zero, &is_one]));
        }
        let weighted = bits
            .iter()
            .enumerate()
            .map(|(index, bit)| {
                Int::mul(
                    self.context,
                    &[bit, &power_of_two(self.context, index as u32)],
                )
            })
            .collect::<Vec<_>>();
        let sum = Int::add(self.context, &weighted.iter().collect::<Vec<_>>());
        self.side_constraints
            .push(to_u(self.context, value, width)._eq(&sum));
        bits
    }

    fn encode_bool_child(
        &mut self,
        expression: &Dynamic<'ctx>,
        depth: usize,
    ) -> Result<Bool<'ctx>, Unsupported> {
        match self.encode(expression, depth)? {
            Encoded::Bool(value) => Ok(value),
            Encoded::BitVector { .. } => Err(Unsupported),
        }
    }

    fn encode_bv_child(
        &mut self,
        expression: &Dynamic<'ctx>,
        depth: usize,
    ) -> Result<(Int<'ctx>, u32), Unsupported> {
        match self.encode(expression, depth)? {
            Encoded::BitVector { value, width } => Ok((value, width)),
            Encoded::Bool(_) => Err(Unsupported),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Unsupported;

pub(crate) fn check_int_reencoded<'ctx>(
    context: &'ctx Context,
    assertions: &[Bool<'ctx>],
    timeout_ms: u32,
    sweep_pair_timeout_ms: u32,
    deadline: Instant,
    rlimit_cap: u32,
) -> (SatResult, u64) {
    if timeout_until(deadline, timeout_ms).is_none() {
        return (SatResult::Unknown, 0);
    }
    let sweep_terms = match collect_divisor_terms(assertions) {
        Ok(terms) => terms,
        Err(Unsupported) => return (SatResult::Unknown, 0),
    };
    let (substitutions, sweep_consumed) =
        sweep_equal_terms(context, &sweep_terms, sweep_pair_timeout_ms, deadline);
    let rewritten_assertions = if substitutions.is_empty() {
        assertions.to_vec()
    } else {
        let pairs = substitutions
            .iter()
            .map(|(from, to)| (from.clone(), to.clone()))
            .collect::<Vec<_>>();
        let pairs = pairs
            .iter()
            .map(|(from, to)| (from, to))
            .collect::<Vec<_>>();
        assertions
            .iter()
            .map(|assertion| assertion.substitute(&pairs).simplify())
            .collect::<Vec<_>>()
    };

    let mut encoder = Encoder::new(context);
    let encoded_assertions = rewritten_assertions
        .iter()
        .map(
            |assertion| match encoder.encode(&Dynamic::from(assertion), 0) {
                Ok(Encoded::Bool(value)) => Some(value),
                _ => None,
            },
        )
        .collect::<Option<Vec<_>>>();
    let Some(encoded_assertions) = encoded_assertions else {
        return (SatResult::Unknown, sweep_consumed);
    };
    // Fixed wall backstop rather than the remaining lane deadline — see
    // the note in prove_terms_equal.
    let solver = Solver::new(context);
    set_solver_params(&solver, context, timeout_ms, rlimit_cap);
    for side_constraint in &encoder.side_constraints {
        solver.assert(side_constraint);
    }
    for assertion in &encoded_assertions {
        solver.assert(assertion);
    }
    let result = solver.check();
    let consumed = sweep_consumed + solver_charge(result, rlimit_cap);
    let verdict = match result {
        SatResult::Unsat => SatResult::Unsat,
        SatResult::Sat => match solver.get_model() {
            Some(model) if confirm_sat_model(context, &model, assertions, &encoder.variables) => {
                SatResult::Sat
            }
            _ => SatResult::Unknown,
        },
        SatResult::Unknown => SatResult::Unknown,
    };
    (verdict, consumed)
}

/// Budget charge for one solver run, deterministic in its outcome: an
/// inconclusive run is charged its full rlimit cap, a completed run
/// nothing. See `solver_charge` in machine_tv.rs for the determinism
/// argument.
fn solver_charge(result: SatResult, rlimit_cap: u32) -> u64 {
    match result {
        SatResult::Unknown => u64::from(rlimit_cap),
        SatResult::Sat | SatResult::Unsat => 0,
    }
}

fn set_solver_params<'ctx>(
    solver: &Solver<'ctx>,
    context: &'ctx Context,
    timeout_ms: u32,
    rlimit: u32,
) {
    let mut params = Params::new(context);
    params.set_u32("timeout", timeout_ms);
    params.set_u32("rlimit", rlimit);
    solver.set_params(&params);
}

fn timeout_until(deadline: Instant, timeout_ms: u32) -> Option<u32> {
    let remaining_ms = deadline.checked_duration_since(Instant::now())?.as_millis();
    if timeout_ms == 0 || remaining_ms == 0 {
        return None;
    }
    Some(remaining_ms.min(u128::from(timeout_ms)) as u32)
}

fn collect_divisor_terms<'ctx>(
    assertions: &[Bool<'ctx>],
) -> Result<Vec<Dynamic<'ctx>>, Unsupported> {
    fn visit<'ctx>(
        expression: &Dynamic<'ctx>,
        depth: usize,
        visited: &mut HashSet<Dynamic<'ctx>>,
        terms: &mut Vec<Dynamic<'ctx>>,
    ) -> Result<(), Unsupported> {
        if depth > MAX_RECURSION_DEPTH {
            return Err(Unsupported);
        }
        if !visited.insert(expression.clone()) {
            return Ok(());
        }
        if visited.len() > MAX_DISTINCT_NODES || !expression.is_app() {
            return Err(Unsupported);
        }
        let kind = expression.decl().kind();
        if matches!(kind, DeclKind::BSDIV | DeclKind::BSDIV_I) {
            let children = expression.children();
            if children.len() != 2 {
                return Err(Unsupported);
            }
            for child in &children {
                let bv = child.as_bv().ok_or(Unsupported)?.simplify();
                if !is_bv_numeral(&bv) && terms.len() < MAX_SWEEP_TERMS {
                    let term = child.clone();
                    if !terms.contains(&term) {
                        terms.push(term);
                    }
                }
            }
        }
        for child in expression.children() {
            visit(&child, depth + 1, visited, terms)?;
        }
        Ok(())
    }

    let mut visited = HashSet::new();
    let mut terms = Vec::new();
    for assertion in assertions {
        visit(&Dynamic::from(assertion), 0, &mut visited, &mut terms)?;
    }
    Ok(terms)
}

fn sweep_equal_terms<'ctx>(
    context: &'ctx Context,
    terms: &[Dynamic<'ctx>],
    sweep_pair_timeout_ms: u32,
    deadline: Instant,
) -> (Vec<(Dynamic<'ctx>, Dynamic<'ctx>)>, u64) {
    let mut consumed = 0u64;
    let mut substitutions = Vec::new();
    for index in 0..terms.len() {
        let Some(value) = terms[index].as_bv() else {
            continue;
        };
        let width = value.get_size();
        for previous in 0..index {
            let Some(previous_value) = terms[previous].as_bv() else {
                continue;
            };
            if previous_value.get_size() != width {
                continue;
            }
            let (equal, pair_consumed) = prove_terms_equal(
                context,
                &terms[index],
                &terms[previous],
                sweep_pair_timeout_ms,
                deadline,
            );
            consumed += pair_consumed;
            if equal {
                substitutions.push((terms[index].clone(), terms[previous].clone()));
                break;
            }
        }
    }
    (substitutions, consumed)
}

fn prove_terms_equal<'ctx>(
    context: &'ctx Context,
    left: &Dynamic<'ctx>,
    right: &Dynamic<'ctx>,
    timeout_ms: u32,
    deadline: Instant,
) -> (bool, u64) {
    if deadline.checked_duration_since(Instant::now()).is_none() {
        return (false, 0);
    }
    let mut encoder = Encoder::new(context);
    let Ok((left, width)) = encoder.encode_bv_child(left, 0) else {
        return (false, 0);
    };
    let Ok((right, right_width)) = encoder.encode_bv_child(right, 0) else {
        return (false, 0);
    };
    if width != right_width {
        return (false, 0);
    }
    let solver = Solver::new(context);
    let rlimit_cap = crate::machine_tv::INT_REENCODING_SWEEP_PAIR_RLIMIT;
    // The wall timeout is a fixed hang backstop: clamping it to the
    // remaining lane deadline made sweep outcomes depend on how much wall
    // time earlier queries had consumed, which varies with machine load.
    // The rlimit cap is the binding deterministic constraint.
    set_solver_params(&solver, context, timeout_ms, rlimit_cap);
    for side_constraint in &encoder.side_constraints {
        solver.assert(side_constraint);
    }
    solver.assert(&left._eq(&right).not());
    let result = solver.check();
    (
        result == SatResult::Unsat,
        solver_charge(result, rlimit_cap),
    )
}

fn confirm_sat_model<'ctx>(
    context: &'ctx Context,
    model: &z3::Model<'ctx>,
    assertions: &[Bool<'ctx>],
    variables: &HashMap<Dynamic<'ctx>, Encoded<'ctx>>,
) -> bool {
    #[cfg(test)]
    SAT_MODEL_CONFIRMATION_COUNT.with(|count| count.set(count.get() + 1));

    let Ok(original_constants) = collect_original_constants(assertions) else {
        return false;
    };
    let mut from = Vec::with_capacity(original_constants.len());
    let mut to = Vec::with_capacity(original_constants.len());
    for original in original_constants {
        from.push(original.clone());
        match original.sort_kind() {
            SortKind::Bool => {
                let replacement = match variables.get(&original) {
                    Some(Encoded::Bool(value)) => {
                        let Some(value) = model.eval(value, true).and_then(|value| value.as_bool())
                        else {
                            return false;
                        };
                        Bool::from_bool(context, value)
                    }
                    None => Bool::from_bool(context, false),
                    Some(Encoded::BitVector { .. }) => return false,
                };
                to.push(Dynamic::from(replacement));
            }
            SortKind::BV => {
                let Some(original_bv) = original.as_bv() else {
                    return false;
                };
                let width = original_bv.get_size();
                let replacement = match variables.get(&original) {
                    Some(Encoded::BitVector {
                        value,
                        width: encoded_width,
                    }) if *encoded_width == width => {
                        let Some(value) = model.eval(value, true) else {
                            return false;
                        };
                        let modulus = power_of_two(context, width);
                        let unsigned = value.modulo(&modulus).simplify().to_string();
                        let Some(bit_vector) = BV::from_str(context, width, &unsigned) else {
                            return false;
                        };
                        bit_vector
                    }
                    None => BV::from_u64(context, 0, width),
                    _ => return false,
                };
                to.push(Dynamic::from(replacement));
            }
            _ => return false,
        }
    }
    let pairs = from.iter().zip(&to).collect::<Vec<_>>();
    assertions
        .iter()
        .all(|assertion| assertion.substitute(&pairs).simplify().as_bool() == Some(true))
}

fn collect_original_constants<'ctx>(
    assertions: &[Bool<'ctx>],
) -> Result<Vec<Dynamic<'ctx>>, Unsupported> {
    fn visit<'ctx>(
        expression: &Dynamic<'ctx>,
        depth: usize,
        visited: &mut HashSet<Dynamic<'ctx>>,
        constants: &mut Vec<Dynamic<'ctx>>,
    ) -> Result<(), Unsupported> {
        if depth > MAX_RECURSION_DEPTH {
            return Err(Unsupported);
        }
        if !visited.insert(expression.clone()) {
            return Ok(());
        }
        if visited.len() > MAX_DISTINCT_NODES || !expression.is_app() {
            return Err(Unsupported);
        }
        let children = expression.children();
        if expression.decl().kind() == DeclKind::UNINTERPRETED {
            if !children.is_empty() {
                return Err(Unsupported);
            }
            if !matches!(expression.sort_kind(), SortKind::Bool | SortKind::BV) {
                return Err(Unsupported);
            }
            constants.push(expression.clone());
        }
        for child in children {
            visit(&child, depth + 1, visited, constants)?;
        }
        Ok(())
    }

    let mut visited = HashSet::new();
    let mut constants = Vec::new();
    for assertion in assertions {
        visit(&Dynamic::from(assertion), 0, &mut visited, &mut constants)?;
    }
    Ok(constants)
}

fn to_u<'ctx>(context: &'ctx Context, value: &Int<'ctx>, width: u32) -> Int<'ctx> {
    let zero = Int::from_i64(context, 0);
    let modulus = power_of_two(context, width);
    let adjusted = Int::add(context, &[value, &modulus]);
    value.lt(&zero).ite(&adjusted, value)
}

fn from_u<'ctx>(context: &'ctx Context, value: &Int<'ctx>, width: u32) -> Int<'ctx> {
    let half = power_of_two(context, width - 1);
    let modulus = power_of_two(context, width);
    let shifted = Int::sub(context, &[value, &modulus]);
    value.ge(&half).ite(&shifted, value)
}

fn wrap<'ctx>(context: &'ctx Context, value: &Int<'ctx>, width: u32) -> Int<'ctx> {
    let modulus = power_of_two(context, width);
    let half = power_of_two(context, width - 1);
    let shifted = Int::add(context, &[value, &half]);
    let quotient = shifted.div(&modulus);
    let multiple = Int::mul(context, &[&modulus, &quotient]);
    Int::sub(context, &[value, &multiple])
}

fn truncating_division<'ctx>(
    context: &'ctx Context,
    dividend: &Int<'ctx>,
    divisor: &Int<'ctx>,
) -> Int<'ctx> {
    let zero = Int::from_i64(context, 0);
    let dividend_nonnegative = dividend.ge(&zero);
    let divisor_positive = divisor.gt(&zero);
    let neg_dividend = dividend.unary_minus();
    let neg_divisor = divisor.unary_minus();

    let nonnegative_positive = dividend.div(divisor);
    let nonnegative_negative = dividend.div(&neg_divisor).unary_minus();
    let negative_positive = neg_dividend.div(divisor).unary_minus();
    let negative_negative = neg_dividend.div(&neg_divisor);
    let nonnegative = divisor_positive.ite(&nonnegative_positive, &nonnegative_negative);
    let negative = divisor_positive.ite(&negative_positive, &negative_negative);
    dividend_nonnegative.ite(&nonnegative, &negative)
}

fn bit_i<'ctx>(context: &'ctx Context, value: &Int<'ctx>, width: u32, index: u32) -> Int<'ctx> {
    let unsigned = to_u(context, value, width);
    let shifted = unsigned.div(&power_of_two(context, index));
    shifted.modulo(&Int::from_i64(context, 2))
}

fn power_of_two<'ctx>(context: &'ctx Context, exponent: u32) -> Int<'ctx> {
    let mut digits = vec![1u8];
    for _ in 0..exponent {
        let mut carry = 0u8;
        for digit in &mut digits {
            let value = *digit * 2 + carry;
            *digit = value % 10;
            carry = value / 10;
        }
        while carry != 0 {
            digits.push(carry % 10);
            carry /= 10;
        }
    }
    let decimal = digits
        .iter()
        .rev()
        .map(|digit| char::from(b'0' + *digit))
        .collect::<String>();
    Int::from_str(context, &decimal).expect("a decimal power of two is a valid Int numeral")
}

fn unsigned_bv_numeral<'ctx>(value: &BV<'ctx>) -> Result<Int<'ctx>, Unsupported> {
    if let Some(unsigned) = value.as_u64() {
        return Int::from_str(value.get_ctx(), &unsigned.to_string()).ok_or(Unsupported);
    }
    let rendering = value.to_string();
    let decimal = if let Some(hex) = rendering.strip_prefix("#x") {
        radix_to_decimal(hex, 16).ok_or(Unsupported)?
    } else if let Some(binary) = rendering.strip_prefix("#b") {
        radix_to_decimal(binary, 2).ok_or(Unsupported)?
    } else if let Some(rest) = rendering.strip_prefix("(_ bv") {
        let numeral = rest.split_whitespace().next().ok_or(Unsupported)?;
        if numeral.is_empty() || !numeral.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Unsupported);
        }
        numeral.to_owned()
    } else {
        return Err(Unsupported);
    };
    Int::from_str(value.get_ctx(), &decimal).ok_or(Unsupported)
}

fn radix_to_decimal(digits: &str, radix: u8) -> Option<String> {
    if digits.is_empty() {
        return None;
    }
    let mut decimal = vec![0u8];
    for digit in digits.bytes() {
        let value = match digit {
            b'0'..=b'9' => digit - b'0',
            b'a'..=b'f' => digit - b'a' + 10,
            b'A'..=b'F' => digit - b'A' + 10,
            _ => return None,
        };
        if value >= radix {
            return None;
        }
        let mut carry = value;
        for decimal_digit in &mut decimal {
            let value = *decimal_digit * radix + carry;
            *decimal_digit = value % 10;
            carry = value / 10;
        }
        while carry != 0 {
            decimal.push(carry % 10);
            carry /= 10;
        }
    }
    Some(
        decimal
            .iter()
            .rev()
            .map(|digit| char::from(b'0' + *digit))
            .collect(),
    )
}

fn simplified_bv_numeral(expression: &Dynamic<'_>) -> Result<Option<String>, Unsupported> {
    let simplified = expression.as_bv().ok_or(Unsupported)?.simplify();
    if is_bv_numeral(&simplified) {
        Ok(Some(unsigned_bv_numeral(&simplified)?.to_string()))
    } else {
        Ok(None)
    }
}

fn is_bv_numeral(value: &BV<'_>) -> bool {
    matches!(
        value.decl().kind(),
        DeclKind::BNUM | DeclKind::BIT0 | DeclKind::BIT1
    )
}

fn small_shift_amount(value: &BV<'_>, width: u32) -> Result<Option<u32>, Unsupported> {
    if !is_bv_numeral(value) {
        return Err(Unsupported);
    }
    let unsigned = unsigned_bv_numeral(value)?.to_string();
    match unsigned.parse::<u32>() {
        Ok(amount) if amount < width => Ok(Some(amount)),
        _ => Ok(None),
    }
}

fn numeral_bit_is_set(decimal: &str, index: u32) -> bool {
    let mut digits = decimal
        .bytes()
        .map(|digit| digit.checked_sub(b'0'))
        .collect::<Option<Vec<_>>>();
    let Some(mut digits) = digits.take() else {
        return false;
    };
    for current_bit in 0..=index {
        let mut remainder = 0u8;
        for digit in &mut digits {
            let value = remainder * 10 + *digit;
            *digit = value / 2;
            remainder = value % 2;
        }
        if current_bit == index {
            return remainder == 1;
        }
    }
    false
}

fn extract_indices(expression: &Dynamic<'_>) -> Option<(u32, u32)> {
    let rendering = expression.to_string();
    let parameters = rendering.split_once("(_ extract ")?.1;
    let mut values = parameters.split_whitespace();
    let high = values.next()?.parse().ok()?;
    let low = values.next()?.trim_end_matches(')').parse().ok()?;
    Some((high, low))
}

#[cfg(test)]
thread_local! {
    static SAT_MODEL_CONFIRMATION_COUNT: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use z3::{
        ast::{Array, Ast, Bool, Dynamic, Int, Real, BV},
        Config, Context, FuncDecl, SatResult, Solver, Sort,
    };

    use super::{
        check_int_reencoded, collect_divisor_terms, confirm_sat_model, from_u, sweep_equal_terms,
        unsigned_bv_numeral, Encoded, Encoder, MAX_BV_WIDTH, SAT_MODEL_CONFIRMATION_COUNT,
    };

    fn context() -> Context {
        let mut config = Config::new();
        config.set_timeout_msec(10_000);
        config.set_param_value("rlimit", "1000000");
        Context::new(&config)
    }

    fn signed_value<'ctx>(context: &'ctx Context, value: &BV<'ctx>) -> Int<'ctx> {
        let unsigned = unsigned_bv_numeral(value).expect("BV numeral");
        from_u(context, &unsigned, value.get_size()).simplify()
    }

    fn assert_encoded_matches(expression: &Dynamic<'_>) {
        let context = expression.get_ctx();
        let mut encoder = Encoder::new(context);
        let encoded = encoder.encode(expression, 0).expect("supported expression");
        assert!(encoder.side_constraints.is_empty());
        match expression.sort_kind() {
            z3::SortKind::BV => {
                let actual = match encoded {
                    Encoded::BitVector { value, .. } => value.simplify(),
                    Encoded::Bool(_) => panic!("expected a BV encoding"),
                };
                let expected = signed_value(context, &expression.as_bv().unwrap().simplify());
                assert_eq!(actual.to_string(), expected.to_string(), "{expression}");
            }
            z3::SortKind::Bool => {
                let actual = match encoded {
                    Encoded::Bool(value) => value.simplify().as_bool(),
                    Encoded::BitVector { .. } => panic!("expected a Bool encoding"),
                };
                let expected = expression.as_bool().unwrap().simplify().as_bool();
                assert_eq!(actual, expected, "{expression}");
            }
            _ => panic!("unsupported test expression sort"),
        }
    }

    fn assert_symbolic_bv_operator<'ctx>(
        context: &'ctx Context,
        operator: impl Fn(&BV<'ctx>, &BV<'ctx>) -> BV<'ctx>,
        values: &[u64],
    ) {
        let left = BV::new_const(context, "symbolic_left", 4);
        let right = BV::new_const(context, "symbolic_right", 4);
        let expression = operator(&left, &right);
        let mut encoder = Encoder::new(context);
        let Encoded::BitVector {
            value: encoded_result,
            width: 4,
        } = encoder
            .encode(&Dynamic::from(&expression), 0)
            .expect("supported symbolic expression")
        else {
            panic!("expected a BV encoding");
        };
        let left_encoded = match encoder.variables.get(&Dynamic::from(&left)).unwrap() {
            Encoded::BitVector { value, .. } => value.clone(),
            Encoded::Bool(_) => panic!("expected a BV input"),
        };
        let right_encoded = match encoder.variables.get(&Dynamic::from(&right)).unwrap() {
            Encoded::BitVector { value, .. } => value.clone(),
            Encoded::Bool(_) => panic!("expected a BV input"),
        };
        for left_value in values {
            for right_value in values {
                let solver = Solver::new(context);
                for side_constraint in &encoder.side_constraints {
                    solver.assert(side_constraint);
                }
                let left_value = BV::from_u64(context, *left_value, 4);
                let right_value = BV::from_u64(context, *right_value, 4);
                solver.assert(&left_encoded._eq(&signed_value(context, &left_value)));
                solver.assert(&right_encoded._eq(&signed_value(context, &right_value)));
                assert_eq!(solver.check(), SatResult::Sat);
                let model = solver.get_model().expect("sat model");
                let actual = model
                    .eval(&encoded_result, true)
                    .expect("Int result")
                    .simplify();
                let expected = operator(&left_value, &right_value).simplify();
                let expected = signed_value(context, &expected);
                assert_eq!(actual.to_string(), expected.to_string());
            }
        }
    }

    fn assert_symbolic_concat(context: &Context) {
        let left = BV::new_const(context, "symbolic_concat_left", 2);
        let right = BV::new_const(context, "symbolic_concat_right", 2);
        let expression = left.concat(&right);
        let mut encoder = Encoder::new(context);
        let Encoded::BitVector {
            value: encoded_result,
            width: 4,
        } = encoder
            .encode(&Dynamic::from(&expression), 0)
            .expect("supported symbolic concat")
        else {
            panic!("expected a BV encoding");
        };
        let left_encoded = match encoder.variables.get(&Dynamic::from(&left)).unwrap() {
            Encoded::BitVector { value, .. } => value.clone(),
            Encoded::Bool(_) => panic!("expected a BV input"),
        };
        let right_encoded = match encoder.variables.get(&Dynamic::from(&right)).unwrap() {
            Encoded::BitVector { value, .. } => value.clone(),
            Encoded::Bool(_) => panic!("expected a BV input"),
        };

        for left_value in 0..4 {
            for right_value in 0..4 {
                let solver = Solver::new(context);
                for side_constraint in &encoder.side_constraints {
                    solver.assert(side_constraint);
                }
                let left_value = BV::from_u64(context, left_value, 2);
                let right_value = BV::from_u64(context, right_value, 2);
                solver.assert(&left_encoded._eq(&signed_value(context, &left_value)));
                solver.assert(&right_encoded._eq(&signed_value(context, &right_value)));
                assert_eq!(solver.check(), SatResult::Sat);
                let model = solver.get_model().expect("sat model");
                let actual = model
                    .eval(&encoded_result, true)
                    .expect("Int result")
                    .simplify();
                let expected = signed_value(context, &left_value.concat(&right_value).simplify());
                assert_eq!(actual.to_string(), expected.to_string());
            }
        }
    }

    fn width_64_adversarial_values() -> Vec<u64> {
        let mut values = vec![
            0,
            1,
            (-1i64) as u64,
            2,
            (-2i64) as u64,
            86_400,
            (-86_400i64) as u64,
            i64::MIN as u64,
            (i64::MIN + 1) as u64,
            i64::MAX as u64,
            (i64::MAX - 1) as u64,
            1u64 << 32,
            (1u64 << 32) - 1,
            1u64 << 31,
            (-(1i64 << 31)) as u64,
            0x1845_c8a0_ce51_2957,
        ];
        for multiplier in [1u64, 2, 1_000_000, 10_000_000_000_000] {
            let base = 86_400 * multiplier;
            values.push(base - 1);
            values.push(base + 1);
        }
        values.sort_unstable();
        values.dedup();
        values
    }

    fn check_query(context: &Context, assertion: &Bool<'_>) -> SatResult {
        check_int_reencoded(
            context,
            std::slice::from_ref(assertion),
            10_000,
            2_000,
            Instant::now() + Duration::from_secs(10),
            crate::machine_tv::INT_REENCODING_RESOURCE_LIMIT,
        )
        .0
    }

    #[test]
    fn width_four_binary_operators_match_z3_bv_evaluation() {
        let context = context();
        for left_value in 0..16 {
            for right_value in 0..16 {
                let left = BV::from_u64(&context, left_value, 4);
                let right = BV::from_u64(&context, right_value, 4);
                for expression in [
                    left.bvadd(&right),
                    left.bvsub(&right),
                    left.bvmul(&right),
                    left.bvsdiv(&right),
                    left.bvudiv(&right),
                    left.bvurem(&right),
                    left.bvand(&right),
                    left.bvor(&right),
                    left.bvxor(&right),
                ] {
                    assert_encoded_matches(&Dynamic::from(expression));
                }
                for expression in [left.bvnot(), left.bvneg()] {
                    assert_encoded_matches(&Dynamic::from(expression));
                }
                for expression in [
                    left._eq(&right),
                    left.bvslt(&right),
                    left.bvsle(&right),
                    left.bvsgt(&right),
                    left.bvsge(&right),
                    left.bvult(&right),
                    left.bvule(&right),
                    left.bvugt(&right),
                    left.bvuge(&right),
                ] {
                    assert_encoded_matches(&Dynamic::from(expression));
                }
            }
        }
    }

    #[test]
    fn width_four_shifts_extracts_and_extensions_match_z3_bv_evaluation() {
        let context = context();
        for value in 0..16 {
            let input = BV::from_u64(&context, value, 4);
            for amount in 0..=5 {
                let shift = BV::from_u64(&context, amount, 4);
                for expression in [
                    input.bvshl(&shift),
                    input.bvlshr(&shift),
                    input.bvashr(&shift),
                ] {
                    assert_encoded_matches(&Dynamic::from(expression));
                }
            }
            for high in 0..4 {
                for low in 0..=high {
                    assert_encoded_matches(&Dynamic::from(input.extract(high, low)));
                }
            }
            for extension in 0..=4 {
                assert_encoded_matches(&Dynamic::from(input.zero_ext(extension)));
                assert_encoded_matches(&Dynamic::from(input.sign_ext(extension)));
            }
        }
    }

    #[test]
    fn width_four_concats_match_z3_bv_evaluation() {
        let context = context();
        for left_width in 1..4 {
            let right_width = 4 - left_width;
            for left_value in 0..(1u64 << left_width) {
                for right_value in 0..(1u64 << right_width) {
                    let left = BV::from_u64(&context, left_value, left_width);
                    let right = BV::from_u64(&context, right_value, right_width);
                    assert_encoded_matches(&Dynamic::from(left.concat(&right)));
                }
            }
        }

        for first_value in 0..2 {
            for second_value in 0..2 {
                for third_value in 0..4 {
                    let first = BV::from_u64(&context, first_value, 1);
                    let second = BV::from_u64(&context, second_value, 1);
                    let third = BV::from_u64(&context, third_value, 2);
                    assert_encoded_matches(&Dynamic::from(first.concat(&second).concat(&third)));
                }
            }
        }
    }

    #[test]
    fn width_64_adversarial_binary_pairs_match_z3_bv_evaluation() {
        let context = context();
        let values = width_64_adversarial_values();

        for left_value in &values {
            for right_value in &values {
                let left = BV::from_u64(&context, *left_value, 64);
                let right = BV::from_u64(&context, *right_value, 64);
                for expression in [
                    left.bvadd(&right),
                    left.bvsub(&right),
                    left.bvmul(&right),
                    left.bvsdiv(&right),
                    left.bvudiv(&right),
                    left.bvurem(&right),
                    left.bvand(&right),
                    left.bvor(&right),
                    left.bvxor(&right),
                ] {
                    assert_encoded_matches(&Dynamic::from(expression));
                }
                for expression in [left.bvnot(), left.bvneg()] {
                    assert_encoded_matches(&Dynamic::from(expression));
                }
                for expression in [
                    left._eq(&right),
                    left.bvslt(&right),
                    left.bvsle(&right),
                    left.bvsgt(&right),
                    left.bvsge(&right),
                    left.bvult(&right),
                    left.bvule(&right),
                    left.bvugt(&right),
                    left.bvuge(&right),
                ] {
                    assert_encoded_matches(&Dynamic::from(expression));
                }
            }
        }
    }

    #[test]
    fn width_64_adversarial_concats_match_z3_bv_evaluation() {
        let context = context();
        for value in width_64_adversarial_values() {
            let input = BV::from_u64(&context, value, 64);
            let high = input.extract(63, 32);
            let low = input.extract(31, 0);
            assert_encoded_matches(&Dynamic::from(high.concat(&low)));

            let reconstructed = input.extract(63, 63).concat(&input.extract(62, 0));
            assert_encoded_matches(&Dynamic::from(reconstructed._eq(&input)));
        }
    }

    #[test]
    fn symbolic_operators_respect_range_constraints_and_symbolic_bitwise_bits() {
        let context = context();
        let values = [0, 1, 7, 8, 15];
        assert_symbolic_bv_operator(&context, |left, right| left.bvadd(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvsdiv(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvand(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvor(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvxor(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvudiv(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvurem(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvxor(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvudiv(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvurem(right), &values);
        assert_symbolic_concat(&context);
    }

    #[test]
    fn int_min_sdiv_minus_one_wraps_to_int_min() {
        let context = context();
        let minimum = BV::from_i64(&context, i64::MIN, 64);
        let minus_one = BV::from_i64(&context, -1, 64);
        let expression = minimum.bvsdiv(&minus_one);
        assert_encoded_matches(&Dynamic::from(expression.clone()));
        assert_eq!(
            signed_value(&context, &expression.simplify()).as_i64(),
            Some(i64::MIN)
        );
    }

    #[test]
    fn sdiv_by_zero_matches_smtlib() {
        let context = context();
        for (dividend, expected) in [(7, -1), (-7, 1), (0, -1)] {
            let expression =
                BV::from_i64(&context, dividend, 64).bvsdiv(&BV::from_i64(&context, 0, 64));
            assert_encoded_matches(&Dynamic::from(expression.clone()));
            assert_eq!(
                signed_value(&context, &expression.simplify()).as_i64(),
                Some(expected)
            );
        }
    }

    #[test]
    fn sdiv_truncates_toward_zero_mixed_signs() {
        let context = context();
        for (dividend, divisor, expected) in
            [(-7, 2, -3), (7, -2, -3), (-7, -2, 3), (-86_401, 86_400, -1)]
        {
            let expression =
                BV::from_i64(&context, dividend, 64).bvsdiv(&BV::from_i64(&context, divisor, 64));
            assert_encoded_matches(&Dynamic::from(expression.clone()));
            assert_eq!(
                signed_value(&context, &expression.simplify()).as_i64(),
                Some(expected)
            );
        }
    }

    #[test]
    fn add_sub_wrap_at_int_bounds() {
        let context = context();
        for expression in [
            BV::from_i64(&context, i64::MAX, 64).bvadd(&BV::from_i64(&context, 1, 64)),
            BV::from_i64(&context, i64::MIN, 64).bvsub(&BV::from_i64(&context, 1, 64)),
        ] {
            assert_encoded_matches(&Dynamic::from(expression.clone()));
        }
        let added = BV::from_i64(&context, i64::MAX, 64).bvadd(&BV::from_i64(&context, 1, 64));
        let subtracted = BV::from_i64(&context, i64::MIN, 64).bvsub(&BV::from_i64(&context, 1, 64));
        assert_eq!(
            signed_value(&context, &added.simplify()).as_i64(),
            Some(i64::MIN)
        );
        assert_eq!(
            signed_value(&context, &subtracted.simplify()).as_i64(),
            Some(i64::MAX)
        );
    }

    #[test]
    fn mul_64x64_high_half_via_sign_extend() {
        let context = context();
        let multiplier = BV::from_u64(&context, 0x1845_c8a0_ce51_2957, 64);
        for value in [i64::MIN, i64::MAX, -1, 1] {
            let expression = BV::from_i64(&context, value, 64)
                .sign_ext(64)
                .bvmul(&multiplier.sign_ext(64))
                .extract(127, 64);
            assert_encoded_matches(&Dynamic::from(expression));
        }
    }

    #[test]
    fn ashr_negative_floors() {
        let context = context();
        for (value, amount, expected) in [(-7, 2, -2), (-1, 1, -1)] {
            let expression =
                BV::from_i64(&context, value, 64).bvashr(&BV::from_u64(&context, amount, 64));
            assert_encoded_matches(&Dynamic::from(expression.clone()));
            assert_eq!(
                signed_value(&context, &expression.simplify()).as_i64(),
                Some(expected)
            );
        }
    }

    #[test]
    fn lshr_high_bit() {
        let context = context();
        let expression =
            BV::from_u64(&context, 1u64 << 63, 64).bvlshr(&BV::from_u64(&context, 63, 64));
        assert_encoded_matches(&Dynamic::from(expression.clone()));
        assert_eq!(
            signed_value(&context, &expression.simplify()).as_i64(),
            Some(1)
        );
    }

    #[test]
    fn sign_and_zero_extend() {
        let context = context();
        let input = BV::from_u64(&context, 0x80, 8);
        let signed = input.sign_ext(56);
        let unsigned = input.zero_ext(56);
        assert_encoded_matches(&Dynamic::from(signed.clone()));
        assert_encoded_matches(&Dynamic::from(unsigned.clone()));
        assert_eq!(
            signed_value(&context, &signed.simplify()).as_i64(),
            Some(-128)
        );
        assert_eq!(
            signed_value(&context, &unsigned.simplify()).as_i64(),
            Some(128)
        );
    }

    #[test]
    fn bvand_bvor_constant_and_symbolic() {
        let context = context();
        let input = BV::from_u64(&context, 0x89ab_cdef, 32);
        let constant = BV::from_u64(&context, 0x00ff_1234, 32);
        assert_encoded_matches(&Dynamic::from(input.bvand(&constant)));
        assert_encoded_matches(&Dynamic::from(input.bvor(&constant)));
        let values = [0, 1, 7, 8, 15];
        assert_symbolic_bv_operator(&context, |left, right| left.bvand(right), &values);
        assert_symbolic_bv_operator(&context, |left, right| left.bvor(right), &values);
    }

    #[test]
    fn bv_128_bit_numerals_are_exact() {
        let context = context();
        for numeral in [
            "170141183460469231731687303715884105737",
            "340282366920938463463374607431768211455",
        ] {
            let value = BV::from_str(&context, MAX_BV_WIDTH, numeral).unwrap();
            let expected = if numeral.starts_with("170") {
                "-170141183460469231731687303715884105719"
            } else {
                "-1"
            };
            assert_eq!(
                signed_value(&context, &value),
                Int::from_str(&context, expected).unwrap()
            );
            assert_encoded_matches(&Dynamic::from(value));
        }
    }

    #[test]
    fn unsupported_operators_and_sorts_return_unknown() {
        let context = context();
        let left = BV::new_const(&context, "unsupported_left", 8);
        let shift = BV::new_const(&context, "symbolic_shift", 8);
        assert_eq!(
            check_query(&context, &left.bvshl(&shift)._eq(&left)),
            SatResult::Unknown
        );
        let input_sort = Sort::bitvector(&context, 8);
        let output_sort = Sort::bitvector(&context, 8);
        let function = FuncDecl::new(&context, "unary_bv_uf", &[&input_sort], &output_sort);
        let application = function.apply(&[&left]).as_bv().unwrap();
        assert_eq!(
            check_query(&context, &application._eq(&left)),
            SatResult::Unknown
        );

        let array = Array::new_const(&context, "unsupported_array", &input_sort, &output_sort);
        let selected = array.select(&left).as_bv().unwrap();
        assert_eq!(
            check_query(&context, &selected._eq(&left)),
            SatResult::Unknown
        );
        let integer = Int::new_const(&context, "unsupported_integer");
        assert_eq!(
            check_query(&context, &integer._eq(&Int::from_i64(&context, 0))),
            SatResult::Unknown
        );
        let real = Real::new_const(&context, "unsupported_real");
        assert_eq!(
            check_query(
                &context,
                &real._eq(&Real::from_real_str(&context, "0", "1").unwrap())
            ),
            SatResult::Unknown
        );
    }

    fn magic_mismatch<'ctx>(context: &'ctx Context, multiplier: u64, shift: u64) -> Bool<'ctx> {
        let input = BV::new_const(context, "magic_division_input", 64);
        let magic = BV::from_u64(context, multiplier, 64);
        let product = input.sign_ext(64).bvmul(&magic.sign_ext(64));
        let high = product.extract(127, 64);
        let quotient = high
            .bvashr(&BV::from_u64(context, shift, 64))
            .bvadd(&high.bvlshr(&BV::from_u64(context, 63, 64)));
        let expected = input.bvsdiv(&BV::from_u64(context, 86_400, 64));
        quotient._eq(&expected).not()
    }

    #[test]
    fn magic_multiplier_equivalence_and_mutants() {
        let context = context();
        let multiplier = 0x1845_c8a0_ce51_2957;
        assert_eq!(
            check_query(&context, &magic_mismatch(&context, multiplier, 13)),
            SatResult::Unsat
        );
        SAT_MODEL_CONFIRMATION_COUNT.with(|count| count.set(0));
        for (mutant, shift) in [(multiplier - 1, 13), (multiplier + 1, 13), (multiplier, 12)] {
            let result = check_query(&context, &magic_mismatch(&context, mutant, shift));
            if result == SatResult::Unsat {
                panic!("a magic-division mutant was unexpectedly proved equivalent");
            }
            assert_eq!(result, SatResult::Sat);
        }
        SAT_MODEL_CONFIRMATION_COUNT.with(|count| assert_eq!(count.get(), 3));
    }

    #[test]
    fn divisor_sweep_substitutes_only_globally_proven_equal_terms() {
        let context = context();
        let left = BV::new_const(&context, "sweep_left", 8);
        let right = BV::new_const(&context, "sweep_right", 8);
        let transformed = left.bvadd(&right).bvsub(&right);
        let assertions = [left
            .bvsdiv(&BV::from_u64(&context, 3, 8))
            ._eq(&transformed.bvsdiv(&BV::from_u64(&context, 5, 8)))];
        let terms = collect_divisor_terms(&assertions).expect("supported query");
        assert!(terms.iter().any(|term| term == &Dynamic::from(&left)));
        assert!(terms
            .iter()
            .any(|term| term == &Dynamic::from(&transformed)));
        let (substitutions, _) = sweep_equal_terms(
            &context,
            &terms,
            2_000,
            Instant::now() + Duration::from_secs(5),
        );
        assert!(substitutions
            .iter()
            .any(|(from, to)| from == &Dynamic::from(&transformed) && to == &Dynamic::from(&left)));
    }

    #[test]
    fn sat_model_confirmation_uses_original_assertions() {
        let context = context();
        let input = BV::new_const(&context, "confirmed_input", 8);
        let assertion = input._eq(&BV::from_u64(&context, 0x80, 8));
        let result = check_query(&context, &assertion);
        assert_eq!(result, SatResult::Sat);
        let mut encoder = Encoder::new(&context);
        encoder
            .encode(&Dynamic::from(&assertion), 0)
            .expect("supported assertion");
        let solver = Solver::new(&context);
        for side_constraint in &encoder.side_constraints {
            solver.assert(side_constraint);
        }
        let Encoded::Bool(formula) = encoder
            .encode(&Dynamic::from(&assertion), 0)
            .expect("supported assertion")
        else {
            panic!("expected Bool formula");
        };
        solver.assert(&formula);
        assert_eq!(solver.check(), SatResult::Sat);
        assert!(confirm_sat_model(
            &context,
            &solver.get_model().unwrap(),
            std::slice::from_ref(&assertion),
            &encoder.variables
        ));
    }

    #[test]
    fn sat_model_confirmation_defaults_absent_original_constants() {
        let context = context();
        let input = BV::new_const(&context, "confirmed_input_present", 8);
        let omitted = BV::new_const(&context, "confirmed_input_omitted", 8);
        let omitted_bool = Bool::new_const(&context, "confirmed_bool_omitted");
        let encoded_input = z3::ast::Int::fresh_const(&context, "confirmed_input_int");
        let solver = Solver::new(&context);
        solver.assert(&encoded_input._eq(&z3::ast::Int::from_i64(&context, 0)));
        assert_eq!(solver.check(), SatResult::Sat);
        let variables = std::collections::HashMap::from([(
            Dynamic::from(&input),
            Encoded::BitVector {
                value: encoded_input,
                width: 8,
            },
        )]);

        let assertions = [input._eq(&omitted), omitted_bool.not()];
        assert!(confirm_sat_model(
            &context,
            &solver.get_model().unwrap(),
            &assertions,
            &variables,
        ));

        let false_under_zero = omitted._eq(&BV::from_u64(&context, 1, 8));
        assert!(!confirm_sat_model(
            &context,
            &solver.get_model().unwrap(),
            std::slice::from_ref(&false_under_zero),
            &variables,
        ));
    }

    #[test]
    fn bool_constants_connectives_ite_and_equality_are_supported() {
        let context = context();
        let left = Bool::new_const(&context, "bool_left");
        let right = Bool::new_const(&context, "bool_right");
        for expression in [
            Bool::and(&context, &[&left, &right]),
            Bool::or(&context, &[&left, &right]),
            left.not(),
            left.implies(&right),
            left.ite(&right, &left),
            left._eq(&right),
        ] {
            let mut encoder = Encoder::new(&context);
            assert!(matches!(
                encoder.encode(&Dynamic::from(expression), 0),
                Ok(Encoded::Bool(_))
            ));
        }
        assert_eq!(
            check_query(&context, &left),
            SatResult::Sat,
            "a zero-arity uninterpreted Bool is a supported input"
        );
    }
}
