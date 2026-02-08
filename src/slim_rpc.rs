//! SLIM-RPC Protocol Parser
//!
//! Handles encoding/decoding between SLIM-RPC and JSON-RPC formats.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// SLIM-RPC protocol version
pub const VERSION: &str = "1.0";

#[derive(Error, Debug)]
pub enum SlimRpcError {
    #[error("Invalid SLIM-RPC format: {0}")]
    ParseError(String),
    #[error("Invalid JSON-RPC format: {0}")]
    JsonRpcError(String),
}

/// SLIM-RPC Request
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlimRpcRequest {
    pub version: String,
    pub method: String,
    pub params: Value,
    pub id: Value,
}

/// JSON-RPC Request (standard format)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub method: String,
    pub params: Value,
    pub id: Value,
}

/// JSON-RPC Response (standard format)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
    pub id: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// SLIM-RPC Response
#[derive(Debug, Clone)]
pub struct SlimRpcResponse {
    pub version: String,
    pub result: Option<Value>,
    pub error: Option<(i32, String)>,
    pub id: Value,
}

impl SlimRpcRequest {
    /// Parse from SLIM format: {version|method|params|id}
    pub fn from_slim(s: &str) -> Result<Self, SlimRpcError> {
        let s = s.trim();
        if !s.starts_with('{') || !s.ends_with('}') {
            return Err(SlimRpcError::ParseError(
                "must be wrapped in {}".to_string(),
            ));
        }

        let inner = &s[1..s.len() - 1];
        let parts: Vec<&str> = split_slim_parts(inner);

        if parts.len() < 4 {
            return Err(SlimRpcError::ParseError(format!(
                "expected 4 parts, got {}",
                parts.len()
            )));
        }

        let version = parts[0].to_string();
        let method = parts[1].to_string();
        let params = parse_slim_value(parts[2])?;
        let id = parse_slim_value(parts[3])?;

        Ok(Self {
            version,
            method,
            params,
            id,
        })
    }

    /// Convert to JSON-RPC request
    pub fn to_json_rpc(&self) -> JsonRpcRequest {
        JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            method: self.method.clone(),
            params: self.params.clone(),
            id: self.id.clone(),
        }
    }

    /// Convert to SLIM format
    pub fn to_slim(&self) -> String {
        format!(
            "{{{}|{}|{}|{}}}",
            self.version,
            self.method,
            value_to_slim(&self.params),
            value_to_slim(&self.id)
        )
    }
}

impl SlimRpcResponse {
    /// Create from JSON-RPC response
    pub fn from_json_rpc(resp: &JsonRpcResponse) -> Self {
        Self {
            version: VERSION.to_string(),
            result: resp.result.clone(),
            error: resp.error.as_ref().map(|e| (e.code, e.message.clone())),
            id: resp.id.clone(),
        }
    }

    /// Convert to SLIM format
    pub fn to_slim(&self) -> String {
        if let Some((code, ref message)) = self.error {
            format!(
                "{{{}|!error|{{code:#{},message:{}}}|{}}}",
                self.version,
                code,
                escape_slim_string(message),
                value_to_slim(&self.id)
            )
        } else {
            format!(
                "{{{}|{}|{}}}",
                self.version,
                value_to_slim(self.result.as_ref().unwrap_or(&Value::Null)),
                value_to_slim(&self.id)
            )
        }
    }
}

/// Split SLIM parts handling nested braces and brackets
fn split_slim_parts(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth_brace = 0;
    let mut depth_bracket = 0;

    for (i, c) in s.char_indices() {
        match c {
            '{' => depth_brace += 1,
            '}' => depth_brace -= 1,
            '[' => depth_bracket += 1,
            ']' => depth_bracket -= 1,
            '|' if depth_brace == 0 && depth_bracket == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Parse a SLIM value to JSON Value
fn parse_slim_value(s: &str) -> Result<Value, SlimRpcError> {
    let s = s.trim();

    if s.is_empty() {
        return Ok(Value::Null);
    }

    // Number: #42 or #3.14
    if s.starts_with('#') {
        let num_str = &s[1..];
        if num_str.contains('.') {
            return num_str
                .parse::<f64>()
                .map(|n| {
                    Value::Number(
                        serde_json::Number::from_f64(n).unwrap_or_else(|| serde_json::Number::from(0)),
                    )
                })
                .map_err(|e| SlimRpcError::ParseError(format!("invalid number: {}", e)));
        } else {
            return num_str
                .parse::<i64>()
                .map(Value::from)
                .map_err(|e| SlimRpcError::ParseError(format!("invalid number: {}", e)));
        }
    }

    // Boolean: ?T or ?F
    if s == "?T" {
        return Ok(Value::Bool(true));
    }
    if s == "?F" {
        return Ok(Value::Bool(false));
    }

    // Null: !null
    if s == "!null" {
        return Ok(Value::Null);
    }

    // Object: {key:value,...}
    if s.starts_with('{') && s.ends_with('}') {
        return parse_slim_object(s);
    }

    // Array: @[elem;elem;...]
    if s.starts_with("@[") && s.ends_with(']') {
        let inner = &s[2..s.len() - 1];
        if inner.is_empty() {
            return Ok(Value::Array(vec![]));
        }
        let mut arr = Vec::new();
        for elem in split_slim_array(inner) {
            arr.push(parse_slim_value(elem)?);
        }
        return Ok(Value::Array(arr));
    }

    // Quoted string: "text"
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        return Ok(Value::String(s[1..s.len() - 1].to_string()));
    }

    // Unquoted string
    Ok(Value::String(s.to_string()))
}

/// Parse SLIM object handling nested structures
fn parse_slim_object(s: &str) -> Result<Value, SlimRpcError> {
    let inner = &s[1..s.len() - 1];
    let mut map = serde_json::Map::new();

    let mut key = String::new();
    let mut value_start = 0;
    let mut in_key = true;
    let mut depth_brace = 0;
    let mut depth_bracket = 0;

    for (i, c) in inner.char_indices() {
        match c {
            '{' => depth_brace += 1,
            '}' => depth_brace -= 1,
            '[' => depth_bracket += 1,
            ']' => depth_bracket -= 1,
            ':' if in_key && depth_brace == 0 && depth_bracket == 0 => {
                key = inner[value_start..i].trim().to_string();
                value_start = i + 1;
                in_key = false;
            }
            ',' if !in_key && depth_brace == 0 && depth_bracket == 0 => {
                let value_str = &inner[value_start..i];
                let value = parse_slim_value(value_str)?;
                map.insert(key.clone(), value);
                value_start = i + 1;
                in_key = true;
            }
            _ => {}
        }
    }

    // Last key-value pair
    if !in_key && !key.is_empty() {
        let value_str = &inner[value_start..];
        let value = parse_slim_value(value_str)?;
        map.insert(key, value);
    }

    Ok(Value::Object(map))
}

/// Split SLIM array elements handling nested structures
fn split_slim_array(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth_brace = 0;
    let mut depth_bracket = 0;

    for (i, c) in s.char_indices() {
        match c {
            '{' => depth_brace += 1,
            '}' => depth_brace -= 1,
            '[' => depth_bracket += 1,
            ']' => depth_bracket -= 1,
            ';' if depth_brace == 0 && depth_bracket == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Convert JSON Value to SLIM format
pub fn value_to_slim(v: &Value) -> String {
    match v {
        Value::Null => "!null".to_string(),
        Value::Bool(true) => "?T".to_string(),
        Value::Bool(false) => "?F".to_string(),
        Value::Number(n) => format!("#{}", n),
        Value::String(s) => escape_slim_string(s),
        Value::Array(arr) => {
            let elements: Vec<String> = arr.iter().map(value_to_slim).collect();
            format!("@[{}]", elements.join(";"))
        }
        Value::Object(map) => {
            let pairs: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}:{}", k, value_to_slim(v)))
                .collect();
            format!("{{{}}}", pairs.join(","))
        }
    }
}

/// Escape string for SLIM format
fn escape_slim_string(s: &str) -> String {
    if s.is_empty() {
        return "\"\"".to_string();
    }
    if s.contains(',') || s.contains(':') || s.contains(' ') || s.contains('|') || s.contains(';') {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

/// Calculate size comparison between SLIM and JSON
pub fn calculate_savings(slim: &str, json: &str) -> (usize, usize, f64) {
    let slim_size = slim.len();
    let json_size = json.len();
    let savings = if json_size > 0 {
        ((json_size - slim_size) as f64 / json_size as f64) * 100.0
    } else {
        0.0
    };
    (slim_size, json_size, savings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_simple_request() {
        let req = SlimRpcRequest::from_slim("{1.0|eth_blockNumber|{}|#1}").unwrap();
        assert_eq!(req.method, "eth_blockNumber");
        assert_eq!(req.id, Value::from(1));
    }

    #[test]
    fn test_parse_request_with_params() {
        let req = SlimRpcRequest::from_slim(
            "{1.0|eth_getBalance|@[0x407d73d8a49eeb85d32cf465507dd71d507100c1;latest]|#1}",
        )
        .unwrap();
        assert_eq!(req.method, "eth_getBalance");
        let params = req.params.as_array().unwrap();
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn test_to_json_rpc() {
        let req = SlimRpcRequest::from_slim("{1.0|eth_blockNumber|{}|#1}").unwrap();
        let json_req = req.to_json_rpc();
        assert_eq!(json_req.jsonrpc, "2.0");
        assert_eq!(json_req.method, "eth_blockNumber");
    }

    #[test]
    fn test_response_to_slim() {
        let json_resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            result: Some(Value::String("0x123".to_string())),
            error: None,
            id: Value::from(1),
        };
        let slim_resp = SlimRpcResponse::from_json_rpc(&json_resp);
        let slim = slim_resp.to_slim();
        assert!(slim.contains("0x123"));
    }

    #[test]
    fn test_savings_calculation() {
        let slim = "{1.0|eth_getBalance|@[0x407d73d8a49eeb85d32cf465507dd71d507100c1;latest]|#1}";
        let json = r#"{"jsonrpc":"2.0","method":"eth_getBalance","params":["0x407d73d8a49eeb85d32cf465507dd71d507100c1","latest"],"id":1}"#;
        let (slim_size, json_size, savings) = calculate_savings(slim, json);
        assert!(slim_size < json_size);
        assert!(savings > 30.0); // At least 30% savings
    }
}
