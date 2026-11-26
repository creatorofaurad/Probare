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
        } else if c == '"' {
            // String literal
            i += 1;
            let mut lit = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '"' {
                    if i + 1 < chars.len() && chars[i + 1] == '"' {
                        lit.push('"');
                        i += 2;
                        continue;
                    }
                    closed = true;
                    i += 1;
                    break;
                }
                lit.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err(ModelParseError::SyntaxError(
                    "unclosed string literal".into(),
                ));
            }
            tokens.push(Token::Atom(lit));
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

#[derive(Clone, Debug, PartialEq, Eq)]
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

fn bv_to_u128(width: u32, value: i128) -> u128 {
    if width >= 128 {
        value as u128
    } else if width == 0 {
        0
    } else {
        (value as u128) & ((1u128 << width) - 1)
    }
}

fn extract_eq_indices(
    param_name: &str,
    cond: &SExpr,
    env: &BTreeMap<String, ModelValue>,
    helpers: &BTreeMap<String, (String, SExpr)>,
) -> Result<Option<Vec<u128>>, ModelParseError> {
    let SExpr::List(items) = cond else {
        return Ok(None);
    };
    if items.is_empty() {
        return Ok(None);
    }
    let SExpr::Atom(op) = &items[0] else {
        return Ok(None);
    };
    if op == "=" && items.len() == 3 {
        if matches!(&items[1], SExpr::Atom(a) if a == param_name) {
            if let ModelValue::BitVec { width, value } =
                parse_value_with_env(&items[2], env, helpers)?
            {
                return Ok(Some(vec![bv_to_u128(width, value)]));
            }
        }
        if matches!(&items[2], SExpr::Atom(a) if a == param_name) {
            if let ModelValue::BitVec { width, value } =
                parse_value_with_env(&items[1], env, helpers)?
            {
                return Ok(Some(vec![bv_to_u128(width, value)]));
            }
        }
    } else if op == "or" {
        let mut all = Vec::new();
        for sub in &items[1..] {
            if let Some(sub_idxs) = extract_eq_indices(param_name, sub, env, helpers)? {
                all.extend(sub_idxs);
            } else {
                return Ok(None);
            }
        }
        return Ok(Some(all));
    }
    Ok(None)
}

fn eval_array_lambda(
    param_name: &str,
    body: &SExpr,
    env: &BTreeMap<String, ModelValue>,
    helpers: &BTreeMap<String, (String, SExpr)>,
) -> Result<ModelValue, ModelParseError> {
    if let SExpr::List(items) = body {
        // Unwrap `(let ((v1 e1) ...) inner)` inside a lambda/helper body.
        if items.len() == 3 {
            if let (SExpr::Atom(op), SExpr::List(bindings), inner) =
                (&items[0], &items[1], &items[2])
            {
                if op == "let" {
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
                                let val = parse_value_with_env(&pair[1], env, helpers)?;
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
                    return eval_array_lambda(param_name, inner, &inner_env, helpers);
                }
            }
        }

        // Evaluate `(ite (= param idx) then_val else_branch)` into `MapArray`.
        if items.len() == 4 {
            if let SExpr::Atom(op) = &items[0] {
                if op == "ite" {
                    if let Some(indices) =
                        extract_eq_indices(param_name, &items[1], env, helpers)?
                    {
                        let then_val = parse_value_with_env(&items[2], env, helpers)?;
                        let else_arr = eval_array_lambda(param_name, &items[3], env, helpers)?;
                        if let ModelValue::MapArray {
                            default,
                            mut stores,
                        } = else_arr
                        {
                            for idx in indices {
                                stores.insert(idx, then_val.clone());
                            }
                            return Ok(ModelValue::MapArray { default, stores });
                        }
                    }
                }
            }
        }
    }

    let default_val = parse_value_with_env(body, env, helpers)?;
    Ok(ModelValue::MapArray {
        default: Box::new(default_val),
        stores: BTreeMap::new(),
    })
}

fn parse_value_with_env(
    sexpr: &SExpr,
    env: &BTreeMap<String, ModelValue>,
    helpers: &BTreeMap<String, (String, SExpr)>,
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
                let value = u128::from_str_radix(rest, 2)
                    .map_err(|_| ModelParseError::InvalidValue(s.clone()))?
                    as i128;
                Ok(ModelValue::BitVec { width, value })
            } else if let Some(rest) = s.strip_prefix("#x") {
                if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(ModelParseError::InvalidValue(s.clone()));
                }
                let width = (rest.len() * 4) as u32;
                let value = u128::from_str_radix(rest, 16)
                    .map_err(|_| ModelParseError::InvalidValue(s.clone()))?
                    as i128;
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
                                    let val = parse_value_with_env(&pair[1], env, helpers)?;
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
                        return parse_value_with_env(body, &inner_env, helpers);
                    }
                }
            }
            // Handle (_ bvN W) and (_ as-array k!N)
            if items.len() == 3 {
                if let (SExpr::Atom(underscore), SExpr::Atom(second), SExpr::Atom(third)) =
                    (&items[0], &items[1], &items[2])
                {
                    if underscore == "_" {
                        if let Some(val_s) = second.strip_prefix("bv") {
                            let val = val_s
                                .parse::<u128>()
                                .map_err(|_| ModelParseError::InvalidValue(second.clone()))?
                                as i128;
                            let width = third
                                .parse::<u32>()
                                .map_err(|_| ModelParseError::InvalidValue(third.clone()))?;
                            return Ok(ModelValue::BitVec { width, value: val });
                        }
                        if second == "as-array" {
                            if let Some((param, helper_body)) = helpers.get(third) {
                                return eval_array_lambda(param, helper_body, env, helpers);
                            }
                            return Err(ModelParseError::InvalidValue(format!(
                                "unresolved as-array helper {third}"
                            )));
                        }
                    }
                }
            }
            // Handle (lambda ((x Sort)) body)
            if items.len() == 3 {
                if let (SExpr::Atom(op), SExpr::List(params), body) =
                    (&items[0], &items[1], &items[2])
                {
                    if op == "lambda" && params.len() == 1 {
                        if let SExpr::List(param_pair) = &params[0] {
                            if let Some(SExpr::Atom(pname)) = param_pair.first() {
                                return eval_array_lambda(pname, body, env, helpers);
                            }
                        }
                    }
                }
            }
            // Handle unary ops: (bvneg x), (not b), (- n)
            if items.len() == 2 {
                if let (SExpr::Atom(op), sub) = (&items[0], &items[1]) {
                    if op == "bvneg" {
                        let sub_val = parse_value_with_env(sub, env, helpers)?;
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
                        let sub_val = parse_value_with_env(sub, env, helpers)?;
                        if let ModelValue::Bool(b) = sub_val {
                            return Ok(ModelValue::Bool(!b));
                        }
                    } else if op == "-" {
                        let sub_val = parse_value_with_env(sub, env, helpers)?;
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
                        let base_val = parse_value_with_env(&items[1], env, helpers)?;
                        let idx_val = parse_value_with_env(&items[2], env, helpers)?;
                        let val = parse_value_with_env(&items[3], env, helpers)?;

                        let idx = match idx_val {
                            ModelValue::BitVec { width, value } => bv_to_u128(width, value),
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
                                let default_val = parse_value_with_env(&items[1], env, helpers)?;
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

    let is_define_fun_model = slice.iter().any(|e| {
        matches!(
            e,
            SExpr::List(items)
                if matches!(items.first(), Some(SExpr::Atom(a)) if a == "define-fun")
        )
    });

    let mut model = Model::new();
    let empty_env = BTreeMap::new();

    if is_define_fun_model {
        // Pass 1: index unary helper definitions `(define-fun k!N ((x Sort)) RetSort body)`
        // referenced by `(_ as-array k!N)`.
        let mut helpers: BTreeMap<String, (String, SExpr)> = BTreeMap::new();
        for entry in slice {
            if let SExpr::List(items) = entry {
                if items.len() == 5
                    && matches!(&items[0], SExpr::Atom(a) if a == "define-fun")
                {
                    if let (SExpr::Atom(fname), SExpr::List(params)) = (&items[1], &items[2]) {
                        if params.len() == 1 {
                            if let SExpr::List(ppair) = &params[0] {
                                if let Some(SExpr::Atom(pname)) = ppair.first() {
                                    helpers.insert(fname.clone(), (pname.clone(), items[4].clone()));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Pass 2: evaluate nullary `(define-fun var () Sort body)` bindings.
        for entry in slice {
            let SExpr::List(items) = entry else {
                return Err(ModelParseError::SyntaxError(
                    "expected define-fun entry in model".into(),
                ));
            };
            if items.len() != 5 || !matches!(&items[0], SExpr::Atom(a) if a == "define-fun") {
                return Err(ModelParseError::SyntaxError(
                    "expected 5-element define-fun entry".into(),
                ));
            }
            let SExpr::Atom(var_name) = &items[1] else {
                return Err(ModelParseError::SyntaxError(
                    "expected variable name atom in define-fun".into(),
                ));
            };
            if let SExpr::List(params) = &items[2] {
                if !params.is_empty() {
                    continue;
                }
            }
            let val = parse_value_with_env(&items[4], &empty_env, &helpers)?;
            model.insert(var_name.clone(), val);
        }
    } else {
        let empty_helpers = BTreeMap::new();
        for pair in slice {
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
                    let val = parse_value_with_env(&items[1], &empty_env, &empty_helpers)?;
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

    Ok(model)
}
