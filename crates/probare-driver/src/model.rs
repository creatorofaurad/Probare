//! Model representation and SMT-LIB 2 model parser.

use std::collections::BTreeMap;
use std::fmt;

/// Extracted model value from solver output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelValue {
    /// Bit-vector value with bit-width and unsigned/2's-complement value.
    BitVec {
        /// Bit-width of the bit-vector.
        width: u32,
        /// Concrete value.
        value: i128,
    },
    /// Boolean value.
    Bool(bool),
    /// Array value with concrete element assignments.
    Array(Vec<ModelValue>),
    /// Array value represented as default value and explicit store points.
    MapArray {
        /// Base/default value of the array.
        default: Box<ModelValue>,
        /// Explicit index assignments.
        stores: BTreeMap<u128, ModelValue>,
    },
}

impl ModelValue {
    /// Returns the integer value if this is a bit-vector.
    pub fn as_i128(&self) -> Option<i128> {
        match self {
            Self::BitVec { value, .. } => Some(*value),
            _ => None,
        }
    }

    /// Returns the bool value if this is a boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Returns the array slice if this is an array.
    pub fn as_array(&self) -> Option<&[ModelValue]> {
        match self {
            Self::Array(arr) => Some(arr),
            _ => None,
        }
    }
}

/// Variable assignments extracted from a counter-model.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Model {
    /// Bindings from variable name to model value.
    pub bindings: BTreeMap<String, ModelValue>,
}

impl Model {
    /// Creates an empty model.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the value bound to the given variable name.
    pub fn get(&self, name: &str) -> Option<&ModelValue> {
        self.bindings.get(name)
    }

    /// Returns integer value for a variable.
    pub fn get_i128(&self, name: &str) -> Option<i128> {
        self.get(name).and_then(ModelValue::as_i128)
    }

    /// Returns bool value for a variable.
    pub fn get_bool(&self, name: &str) -> Option<bool> {
        self.get(name).and_then(ModelValue::as_bool)
    }

    /// Inserts a variable binding.
    pub fn insert(&mut self, name: String, val: ModelValue) {
        self.bindings.insert(name, val);
    }
}

/// Errors that can occur when parsing a solver model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelParseError {
    /// Syntax error or unexpected token.
    SyntaxError(String),
    /// Unbalanced or malformed S-expression.
    MalformedSExpr,
    /// Unrecognized value representation.
    InvalidValue(String),
}

impl fmt::Display for ModelParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SyntaxError(msg) => write!(f, "model syntax error: {msg}"),
            Self::MalformedSExpr => write!(f, "malformed or unbalanced S-expression in model"),
            Self::InvalidValue(val) => write!(f, "invalid model value: {val}"),
        }
    }
}

impl std::error::Error for ModelParseError {}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Atom(String),
}

fn tokenize(input: &str) -> Result<Vec<Token>, ModelParseError> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        match chars[i] {
            c if c.is_whitespace() => i += 1,
            ';' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '(' => {
                tokens.push(Token::Open);
                i += 1;
            }
            ')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            '|' => {
                i += 1;
                let start = i;
                while i < chars.len() && chars[i] != '|' {
                    i += 1;
                }
                if i >= chars.len() {
                    return Err(ModelParseError::SyntaxError("unclosed | symbol".into()));
                }
                tokens.push(Token::Atom(chars[start..i].iter().collect()));
                i += 1;
            }
            '"' => {
                i += 1;
                let mut lit = String::new();
                loop {
                    if i >= chars.len() {
                        return Err(ModelParseError::SyntaxError("unclosed string".into()));
                    }
                    if chars[i] == '"' {
                        if chars.get(i + 1) == Some(&'"') {
                            lit.push('"');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    lit.push(chars[i]);
                    i += 1;
                }
                tokens.push(Token::Atom(lit));
            }
            _ => {
                let start = i;
                while i < chars.len()
                    && !chars[i].is_whitespace()
                    && !matches!(chars[i], '(' | ')' | ';' | '|')
                {
                    i += 1;
                }
                tokens.push(Token::Atom(chars[start..i].iter().collect()));
            }
        }
    }
    Ok(tokens)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SExpr {
    Atom(String),
    List(Vec<SExpr>),
}

fn parse_sexpr(tokens: &[Token], pos: &mut usize) -> Result<SExpr, ModelParseError> {
    match tokens.get(*pos) {
        Some(Token::Open) => {
            *pos += 1;
            let mut list = Vec::new();
            while *pos < tokens.len() && tokens[*pos] != Token::Close {
                list.push(parse_sexpr(tokens, pos)?);
            }
            if tokens.get(*pos) != Some(&Token::Close) {
                return Err(ModelParseError::MalformedSExpr);
            }
            *pos += 1;
            Ok(SExpr::List(list))
        }
        Some(Token::Atom(s)) => {
            *pos += 1;
            Ok(SExpr::Atom(s.clone()))
        }
        Some(Token::Close) | None => Err(ModelParseError::MalformedSExpr),
    }
}

fn bv_to_u128(width: u32, value: i128) -> u128 {
    if width >= 128 {
        value as u128
    } else if width == 0 {
        0
    } else {
        (value as u128) & ((1u128 << width) - 1)
    }
}

type HelperMap = BTreeMap<String, (String, SExpr)>;

fn extract_unary_param(params: &[SExpr]) -> Option<&str> {
    let [SExpr::List(pair)] = params else {
        return None;
    };
    match pair.first() {
        Some(SExpr::Atom(name)) => Some(name.as_str()),
        _ => None,
    }
}

fn eval_let_bindings(
    bindings: &[SExpr],
    env: &BTreeMap<String, ModelValue>,
    helpers: &HelperMap,
) -> Result<BTreeMap<String, ModelValue>, ModelParseError> {
    let mut inner_env = env.clone();
    let mut evaluated = Vec::with_capacity(bindings.len());
    for binding in bindings {
        let SExpr::List(pair) = binding else {
            return Err(ModelParseError::SyntaxError(
                "expected (var expr) in let".into(),
            ));
        };
        let [SExpr::Atom(var), expr] = pair.as_slice() else {
            return Err(ModelParseError::SyntaxError(
                "expected (var expr) in let".into(),
            ));
        };
        evaluated.push((var.clone(), parse_value_with_env(expr, env, helpers)?));
    }
    inner_env.extend(evaluated);
    Ok(inner_env)
}

fn extract_eq_indices(
    param: &str,
    cond: &SExpr,
    env: &BTreeMap<String, ModelValue>,
    helpers: &HelperMap,
) -> Result<Option<Vec<u128>>, ModelParseError> {
    let SExpr::List(items) = cond else {
        return Ok(None);
    };
    match items.as_slice() {
        [SExpr::Atom(op), lhs, rhs] if op == "=" => {
            let expr = match (lhs, rhs) {
                (SExpr::Atom(a), other) | (other, SExpr::Atom(a)) if a == param => other,
                _ => return Ok(None),
            };
            if let ModelValue::BitVec { width, value } = parse_value_with_env(expr, env, helpers)? {
                return Ok(Some(vec![bv_to_u128(width, value)]));
            }
            Ok(None)
        }
        [SExpr::Atom(op), rest @ ..] if op == "or" => {
            let mut all = Vec::new();
            for sub in rest {
                let Some(sub_idxs) = extract_eq_indices(param, sub, env, helpers)? else {
                    return Ok(None);
                };
                all.extend(sub_idxs);
            }
            Ok(Some(all))
        }
        _ => Ok(None),
    }
}

fn eval_array_lambda(
    param: &str,
    body: &SExpr,
    env: &BTreeMap<String, ModelValue>,
    helpers: &HelperMap,
) -> Result<ModelValue, ModelParseError> {
    if let SExpr::List(items) = body {
        match items.as_slice() {
            [SExpr::Atom(op), SExpr::List(bindings), inner] if op == "let" => {
                let inner_env = eval_let_bindings(bindings, env, helpers)?;
                return eval_array_lambda(param, inner, &inner_env, helpers);
            }
            [SExpr::Atom(op), cond, then_e, else_e] if op == "ite" => {
                if let Some(indices) = extract_eq_indices(param, cond, env, helpers)? {
                    let then_val = parse_value_with_env(then_e, env, helpers)?;
                    if let ModelValue::MapArray {
                        default,
                        mut stores,
                    } = eval_array_lambda(param, else_e, env, helpers)?
                    {
                        for idx in indices {
                            stores.insert(idx, then_val.clone());
                        }
                        return Ok(ModelValue::MapArray { default, stores });
                    }
                }
            }
            _ => {}
        }
    }
    Ok(ModelValue::MapArray {
        default: Box::new(parse_value_with_env(body, env, helpers)?),
        stores: BTreeMap::new(),
    })
}

fn parse_radix_bv(
    raw: &str,
    digits: &str,
    radix: u32,
    bits: u32,
) -> Result<ModelValue, ModelParseError> {
    if digits.is_empty() {
        return Err(ModelParseError::InvalidValue(raw.to_string()));
    }
    let value = u128::from_str_radix(digits, radix)
        .map_err(|_| ModelParseError::InvalidValue(raw.to_string()))? as i128;
    Ok(ModelValue::BitVec {
        width: (digits.len() as u32) * bits,
        value,
    })
}

fn parse_atom_value(
    s: &str,
    env: &BTreeMap<String, ModelValue>,
) -> Result<ModelValue, ModelParseError> {
    if let Some(bound) = env.get(s) {
        return Ok(bound.clone());
    }
    if let Some(rest) = s.strip_prefix("#b") {
        parse_radix_bv(s, rest, 2, 1)
    } else if let Some(rest) = s.strip_prefix("#x") {
        parse_radix_bv(s, rest, 16, 4)
    } else if s == "true" {
        Ok(ModelValue::Bool(true))
    } else if s == "false" {
        Ok(ModelValue::Bool(false))
    } else if let Ok(value) = s.parse::<i128>() {
        Ok(ModelValue::BitVec { width: 64, value })
    } else {
        Err(ModelParseError::InvalidValue(s.to_string()))
    }
}

fn parse_value_with_env(
    sexpr: &SExpr,
    env: &BTreeMap<String, ModelValue>,
    helpers: &HelperMap,
) -> Result<ModelValue, ModelParseError> {
    let items = match sexpr {
        SExpr::Atom(s) => return parse_atom_value(s, env),
        SExpr::List(items) => items,
    };
    let invalid = || ModelParseError::InvalidValue(format!("{sexpr:?}"));

    match items.as_slice() {
        [SExpr::Atom(op), SExpr::List(bindings), body] if op == "let" => {
            parse_value_with_env(body, &eval_let_bindings(bindings, env, helpers)?, helpers)
        }
        [SExpr::Atom(u), SExpr::Atom(second), SExpr::Atom(third)] if u == "_" => {
            if let Some(val_s) = second.strip_prefix("bv") {
                let value = val_s
                    .parse::<u128>()
                    .map_err(|_| ModelParseError::InvalidValue(second.clone()))?
                    as i128;
                let width = third
                    .parse::<u32>()
                    .map_err(|_| ModelParseError::InvalidValue(third.clone()))?;
                return Ok(ModelValue::BitVec { width, value });
            }
            if second == "as-array" {
                let (param, helper_body) = helpers.get(third).ok_or_else(|| {
                    ModelParseError::InvalidValue(format!("unresolved as-array {third}"))
                })?;
                return eval_array_lambda(param, helper_body, env, helpers);
            }
            Err(invalid())
        }
        [SExpr::Atom(op), SExpr::List(params), body] if op == "lambda" => {
            let pname = extract_unary_param(params).ok_or_else(invalid)?;
            eval_array_lambda(pname, body, env, helpers)
        }
        [SExpr::Atom(op), sub] if matches!(op.as_str(), "bvneg" | "not" | "-") => {
            match (op.as_str(), parse_value_with_env(sub, env, helpers)?) {
                ("bvneg", ModelValue::BitVec { width, value }) => Ok(ModelValue::BitVec {
                    width,
                    value: bv_to_u128(width, (value as u128).wrapping_neg() as i128) as i128,
                }),
                ("not", ModelValue::Bool(b)) => Ok(ModelValue::Bool(!b)),
                ("-", ModelValue::BitVec { width, value }) => Ok(ModelValue::BitVec {
                    width,
                    value: value.wrapping_neg(),
                }),
                _ => Err(invalid()),
            }
        }
        [SExpr::Atom(op), base_e, idx_e, val_e] if op == "store" => {
            let base = parse_value_with_env(base_e, env, helpers)?;
            let idx = parse_value_with_env(idx_e, env, helpers)?;
            let val = parse_value_with_env(val_e, env, helpers)?;
            let ModelValue::BitVec { width, value } = idx else {
                return Err(ModelParseError::InvalidValue(
                    "non-bitvec store index".into(),
                ));
            };
            let ModelValue::MapArray {
                default,
                mut stores,
            } = base
            else {
                return Err(ModelParseError::InvalidValue(
                    "store on non-array base".into(),
                ));
            };
            stores.insert(bv_to_u128(width, value), val);
            Ok(ModelValue::MapArray { default, stores })
        }
        [SExpr::List(as_const), default_e] if matches!(as_const.as_slice(), [SExpr::Atom(a), SExpr::Atom(c), ..] if a == "as" && c == "const") => {
            Ok(ModelValue::MapArray {
                default: Box::new(parse_value_with_env(default_e, env, helpers)?),
                stores: BTreeMap::new(),
            })
        }
        _ => Err(invalid()),
    }
}

/// Parses an SMT-LIB 2 `(get-value ...)` or `(get-model)` response into a [`Model`].
///
/// Supports all four canonical SMT-LIB 2 array-model encodings:
/// - `((as const (Array ...)) default)`
/// - `(store base idx val)` (including Z3 `let`-compressed store chains)
/// - `(lambda ((x Sort)) body)`
/// - `(_ as-array k!N)` paired with `(define-fun k!N ((x Sort)) ElemSort body)`
pub fn parse_model(input: &str) -> Result<Model, ModelParseError> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return Ok(Model::default());
    }
    let mut pos = 0;
    let sexpr = parse_sexpr(&tokens, &mut pos)?;
    if pos != tokens.len() {
        return Err(ModelParseError::MalformedSExpr);
    }
    let SExpr::List(entries) = sexpr else {
        return Err(ModelParseError::SyntaxError("expected outer list".into()));
    };
    let slice = match entries.first() {
        Some(SExpr::Atom(tag)) if tag == "model" => &entries[1..],
        _ => &entries[..],
    };
    let is_define_fun = slice.iter().any(|e| {
        matches!(e, SExpr::List(items) if matches!(items.first(), Some(SExpr::Atom(a)) if a == "define-fun"))
    });

    let mut model = Model::new();
    let empty_env = BTreeMap::new();
    if is_define_fun {
        let mut helpers: HelperMap = BTreeMap::new();
        for entry in slice {
            if let SExpr::List(items) = entry {
                if let [SExpr::Atom(df), SExpr::Atom(fname), SExpr::List(params), _, body] =
                    items.as_slice()
                {
                    if df == "define-fun" {
                        if let Some(pname) = extract_unary_param(params) {
                            helpers.insert(fname.clone(), (pname.to_string(), body.clone()));
                        }
                    }
                }
            }
        }
        for entry in slice {
            let SExpr::List(items) = entry else {
                return Err(ModelParseError::SyntaxError(
                    "expected define-fun entry".into(),
                ));
            };
            let [SExpr::Atom(df), SExpr::Atom(var), params, _, body] = items.as_slice() else {
                return Err(ModelParseError::SyntaxError(
                    "expected 5-element define-fun".into(),
                ));
            };
            if df != "define-fun" {
                return Err(ModelParseError::SyntaxError(
                    "expected 5-element define-fun".into(),
                ));
            }
            if matches!(params, SExpr::List(p) if !p.is_empty()) {
                continue;
            }
            model.insert(
                var.clone(),
                parse_value_with_env(body, &empty_env, &helpers)?,
            );
        }
    } else {
        let empty_helpers = BTreeMap::new();
        for pair in slice {
            let SExpr::List(items) = pair else {
                return Err(ModelParseError::SyntaxError(
                    "expected (var value) pair".into(),
                ));
            };
            let [SExpr::Atom(var), val_expr] = items.as_slice() else {
                return Err(ModelParseError::SyntaxError(
                    "expected (var value) pair".into(),
                ));
            };
            model.insert(
                var.clone(),
                parse_value_with_env(val_expr, &empty_env, &empty_helpers)?,
            );
        }
    }
    Ok(model)
}
