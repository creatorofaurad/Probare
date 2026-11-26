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
        self.get(name).and_then(|v| v.as_i128())
    }

    /// Returns bool value for a variable.
    pub fn get_bool(&self, name: &str) -> Option<bool> {
        self.get(name).and_then(|v| v.as_bool())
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
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == ';' {
            // Comment until newline
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '(' {
            tokens.push(Token::Open);
            i += 1;
        } else if c == ')' {
            tokens.push(Token::Close);
            i += 1;
        } else if c == '|' {
            // Quoted symbol
            i += 1;
            let mut sym = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '|' {
                    closed = true;
                    i += 1;
                    break;
                }
                sym.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err(ModelParseError::SyntaxError("unclosed | symbol".into()));
            }
            tokens.push(Token::Atom(sym));
        } else {
            // Standard atom
            let mut atom = String::new();
            while i < chars.len()
                && !chars[i].is_whitespace()
                && chars[i] != '('
                && chars[i] != ')'
                && chars[i] != ';'
                && chars[i] != '|'
            {
                atom.push(chars[i]);
                i += 1;
            }
            tokens.push(Token::Atom(atom));
        }
    }

    Ok(tokens)
}

#[derive(Debug, PartialEq, Eq)]
enum SExpr {
    Atom(String),
    List(Vec<SExpr>),
}

fn parse_sexpr(tokens: &[Token], pos: &mut usize) -> Result<SExpr, ModelParseError> {
    if *pos >= tokens.len() {
        return Err(ModelParseError::MalformedSExpr);
    }

    match &tokens[*pos] {
        Token::Open => {
            *pos += 1;
            let mut list = Vec::new();
            while *pos < tokens.len() && tokens[*pos] != Token::Close {
                let elem = parse_sexpr(tokens, pos)?;
                list.push(elem);
            }
            if *pos >= tokens.len() || tokens[*pos] != Token::Close {
                return Err(ModelParseError::MalformedSExpr);
            }
            *pos += 1;
            Ok(SExpr::List(list))
        }
        Token::Atom(s) => {
            *pos += 1;
            Ok(SExpr::Atom(s.clone()))
        }
        Token::Close => Err(ModelParseError::MalformedSExpr),
    }
}

fn parse_value(sexpr: &SExpr) -> Result<ModelValue, ModelParseError> {
    parse_value_with_env(sexpr, &BTreeMap::new())
}

fn parse_value_with_env(
    sexpr: &SExpr,
    env: &BTreeMap<String, ModelValue>,
) -> Result<ModelValue, ModelParseError> {
    match sexpr {
        SExpr::Atom(s) => {
            if let Some(bound) = env.get(s) {
                return Ok(bound.clone());
            }
            if let Some(rest) = s.strip_prefix("#b") {
                if rest.is_empty() || !rest.chars().all(|c| c == '0' || c == '1') {
                    return Err(ModelParseError::InvalidValue(s.clone()));
                }
                let width = rest.len() as u32;
                let value = i128::from_str_radix(rest, 2)
                    .map_err(|_| ModelParseError::InvalidValue(s.clone()))?;
                Ok(ModelValue::BitVec { width, value })
            } else if let Some(rest) = s.strip_prefix("#x") {
                if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(ModelParseError::InvalidValue(s.clone()));
                }
                let width = (rest.len() * 4) as u32;
                let value = i128::from_str_radix(rest, 16)
                    .map_err(|_| ModelParseError::InvalidValue(s.clone()))?;
                Ok(ModelValue::BitVec { width, value })
            } else if s == "true" {
                Ok(ModelValue::Bool(true))
            } else if s == "false" {
                Ok(ModelValue::Bool(false))
            } else if let Ok(val) = s.parse::<i128>() {
                Ok(ModelValue::BitVec {
                    width: 64,
                    value: val,
                })
            } else {
                Err(ModelParseError::InvalidValue(s.clone()))
            }
        }
        SExpr::List(items) => {
            // Handle SMT-LIB 2.6 (let ((v1 e1) (v2 e2) ...) body) emitted by Z3 for
            // deeply nested array store chains (e.g. a!1, a!2, ...).
            if items.len() == 3 {
                if let (SExpr::Atom(let_sym), SExpr::List(bindings), body) =
                    (&items[0], &items[1], &items[2])
                {
                    if let_sym == "let" {
                        let mut evaluated = Vec::with_capacity(bindings.len());
                        for binding in bindings {
                            match binding {
                                SExpr::List(pair) if pair.len() == 2 => {
                                    let var_name = match &pair[0] {
                                        SExpr::Atom(name) => name.clone(),
                                        _ => {
                                            return Err(ModelParseError::SyntaxError(
                                                "expected let binding variable atom".into(),
                                            ))
                                        }
                                    };
                                    // Parallel binding semantics: evaluate against outer `env`.
                                    let val = parse_value_with_env(&pair[1], env)?;
                                    evaluated.push((var_name, val));
                                }
                                _ => {
                                    return Err(ModelParseError::SyntaxError(
                                        "expected (var expr) binding in let".into(),
                                    ))
                                }
                            }
                        }
                        let mut inner_env = env.clone();
                        for (k, v) in evaluated {
                            inner_env.insert(k, v);
                        }
                        return parse_value_with_env(body, &inner_env);
                    }
                }
            }
            // Handle (_ bvN W)
            if items.len() == 3 {
                if let (SExpr::Atom(underscore), SExpr::Atom(bv_s), SExpr::Atom(w_s)) =
                    (&items[0], &items[1], &items[2])
                {
                    if underscore == "_" && bv_s.starts_with("bv") {
                        let val_s = &bv_s[2..];
                        let val = val_s
                            .parse::<i128>()
                            .map_err(|_| ModelParseError::InvalidValue(bv_s.clone()))?;
                        let width = w_s
                            .parse::<u32>()
                            .map_err(|_| ModelParseError::InvalidValue(w_s.clone()))?;
                        return Ok(ModelValue::BitVec { width, value: val });
                    }
                }
            }
            // Handle unary ops: (bvneg x), (not b), (- n)
            if items.len() == 2 {
                if let (SExpr::Atom(op), sub) = (&items[0], &items[1]) {
                    if op == "bvneg" {
                        let sub_val = parse_value_with_env(sub, env)?;
                        if let ModelValue::BitVec { width, value } = sub_val {
                            let mask = if width >= 128 {
                                !0
                            } else {
                                (1i128 << width) - 1
                            };
                            let neg_val = (-value) & mask;
                            return Ok(ModelValue::BitVec {
                                width,
                                value: neg_val,
                            });
                        }
                    } else if op == "not" {
                        let sub_val = parse_value_with_env(sub, env)?;
                        if let ModelValue::Bool(b) = sub_val {
                            return Ok(ModelValue::Bool(!b));
                        }
                    } else if op == "-" {
                        let sub_val = parse_value_with_env(sub, env)?;
                        if let ModelValue::BitVec { width, value } = sub_val {
                            return Ok(ModelValue::BitVec {
                                width,
                                value: -value,
                            });
                        }
                    }
                }
            }
            // Handle (store base idx val)
            if items.len() == 4 {
                if let SExpr::Atom(op) = &items[0] {
                    if op == "store" {
                        let base_val = parse_value_with_env(&items[1], env)?;
                        let idx_val = parse_value_with_env(&items[2], env)?;
                        let val = parse_value_with_env(&items[3], env)?;

                        let idx = match idx_val {
                            ModelValue::BitVec { value, .. } => value as u128,
                            _ => {
                                return Err(ModelParseError::InvalidValue(
                                    "non-bitvec array index in store".into(),
                                ))
                            }
                        };

                        if let ModelValue::MapArray {
                            default,
                            mut stores,
                        } = base_val
                        {
                            stores.insert(idx, val);
                            return Ok(ModelValue::MapArray { default, stores });
                        } else {
                            return Err(ModelParseError::InvalidValue(
                                "array store on non-array base".into(),
                            ));
                        }
                    }
                }
            }

            // Handle ((as const (Array ...)) default_val)
            if items.len() == 2 {
                if let SExpr::List(as_const_items) = &items[0] {
                    if as_const_items.len() >= 2 {
                        if let (SExpr::Atom(as_sym), SExpr::Atom(const_sym)) =
                            (&as_const_items[0], &as_const_items[1])
                        {
                            if as_sym == "as" && const_sym == "const" {
                                let default_val = parse_value_with_env(&items[1], env)?;
                                return Ok(ModelValue::MapArray {
                                    default: Box::new(default_val),
                                    stores: BTreeMap::new(),
                                });
                            }
                        }
                    }
                }
            }

            Err(ModelParseError::InvalidValue(format!("{sexpr:?}")))
        }
    }
}

/// Parses an SMT-LIB 2 `(get-value ...)` output response into a [`Model`].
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

    let mut model = Model::new();
    match sexpr {
        SExpr::List(pairs) => {
            for pair in pairs {
                match pair {
                    SExpr::List(items) if items.len() == 2 => {
                        let var_name = match &items[0] {
                            SExpr::Atom(name) => name.clone(),
                            _ => {
                                return Err(ModelParseError::SyntaxError(
                                    "expected variable name atom".into(),
                                ))
                            }
                        };
                        let val = parse_value(&items[1])?;
                        model.insert(var_name, val);
                    }
                    _ => {
                        return Err(ModelParseError::SyntaxError(
                            "expected (var value) pair".into(),
                        ))
                    }
                }
            }
        }
        _ => return Err(ModelParseError::SyntaxError("expected outer list".into())),
    }

    Ok(model)
}
