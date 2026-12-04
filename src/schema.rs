use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldDef {
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// 一种产物的字段约定。版本由服务端在注册时递增，不做人工管理。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaDef {
    pub kind: String,
    pub fields: Vec<FieldDef>,
}

impl SchemaDef {
    pub fn validate_shape(&self) -> Result<(), String> {
        if self.kind.trim().is_empty() {
            return Err("kind 不能为空".to_string());
        }
        if self.fields.is_empty() {
            return Err("fields 不能为空".to_string());
        }
        let mut seen = std::collections::HashSet::new();
        for field in &self.fields {
            if field.key.trim().is_empty() {
                return Err("字段 key 不能为空".to_string());
            }
            if !seen.insert(field.key.clone()) {
                return Err(format!("字段 key 重复: {}", field.key));
            }
            let ty = field.field_type.to_ascii_lowercase();
            let supported = matches!(
                ty.as_str(),
                "string"
                    | "text"
                    | "integer"
                    | "int"
                    | "number"
                    | "float"
                    | "double"
                    | "boolean"
                    | "bool"
                    | "enum"
                    | "array_string"
                    | "array"
                    | "array_enum"
                    | "object"
            );
            if !supported {
                return Err(format!(
                    "字段 {} 的类型 '{}' 不受支持",
                    field.key, field.field_type
                ));
            }
            if (ty == "enum" || ty == "array_enum") && field.options.is_empty() {
                return Err(format!("枚举字段 {} 必须提供 options", field.key));
            }
        }
        Ok(())
    }
}

/// 校验结构化结果，返回全部错误（空表示通过）。
pub fn validate_values(schema: &SchemaDef, values: &Map<String, Value>) -> Vec<String> {
    let mut errors = Vec::new();
    for field in &schema.fields {
        match values.get(&field.key) {
            None | Some(Value::Null) => {
                if field.required {
                    errors.push(format!("缺少必填字段 '{}'", field.key));
                }
            }
            Some(value) => {
                if let Err(msg) = check_type(field, value) {
                    errors.push(msg);
                }
            }
        }
    }
    errors
}

fn check_type(field: &FieldDef, value: &Value) -> Result<(), String> {
    let ty = field.field_type.to_ascii_lowercase();
    let ok = match ty.as_str() {
        "string" | "text" => value.is_string(),
        "integer" | "int" => value.is_i64() || value.is_u64(),
        "number" | "float" | "double" => value.is_number(),
        "boolean" | "bool" => value.is_boolean(),
        "enum" => match value.as_str() {
            Some(s) => {
                if field.options.iter().any(|o| o == s) {
                    return Ok(());
                }
                return Err(format!(
                    "字段 '{}' 的值 '{}' 不在枚举范围 {:?} 内",
                    field.key, s, field.options
                ));
            }
            None => false,
        },
        "array_string" | "array" => match value.as_array() {
            Some(items) => items.iter().all(|v| v.is_string()),
            None => false,
        },
        "array_enum" => match value.as_array() {
            Some(items) => items.iter().all(|v| match v.as_str() {
                Some(s) => field.options.iter().any(|o| o == s),
                None => false,
            }),
            None => false,
        },
        "object" => value.is_object(),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "字段 '{}' 的值类型不符合要求（期望 {}）",
            field.key, field.field_type
        ))
    }
}
