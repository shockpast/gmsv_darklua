use std::ffi::c_int;

use serde_json::{Map, Number, Value};

use crate::lua::{Lua, LuaType};

fn lua_string(lua: &Lua, index: c_int) -> Result<String, String> {
    unsafe {
        let mut len = 0u32;
        let ptr = lua.get_string(index, &mut len);

        if ptr.is_null() {
            return Err("invalid Lua string".into());
        }

        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize);

        String::from_utf8(bytes.to_vec()).map_err(|e| format!("invalid UTF-8 string: {e}"))
    }
}

pub fn lua_to_json(lua: &Lua, index: c_int) -> Result<Value, String> {
    unsafe {
        match lua.get_type(index) {
            ty if ty == LuaType::Nil as c_int => Ok(Value::Null),

            ty if ty == LuaType::Boolean as c_int => Ok(Value::Bool(lua.get_bool(index))),

            ty if ty == LuaType::Number as c_int => {
                let number = lua.get_number(index);

                Number::from_f64(number)
                    .map(Value::Number)
                    .ok_or_else(|| "invalid Lua number".into())
            }

            ty if ty == LuaType::String as c_int => Ok(Value::String(lua_string(lua, index)?)),

            ty if ty == LuaType::Table as c_int => lua_table_to_json(lua, index),

            ty => {
                let name = lua.get_type_name(ty);

                Err(format!(
                    "unsupported Lua type: {}",
                    if name.is_null() {
                        "unknown"
                    } else {
                        std::ffi::CStr::from_ptr(name).to_str().unwrap_or("unknown")
                    }
                ))
            }
        }
    }
}

fn lua_table_to_json(lua: &Lua, index: c_int) -> Result<Value, String> {
    unsafe {
        lua.push(index);

        let table_index = lua.top();

        lua.push_nil();

        let mut array_entries: Vec<(u64, Value)> = Vec::new();
        let mut object_entries: Vec<(String, Value)> = Vec::new();

        let mut array_possible = true;
        let mut object_possible = true;

        while lua.next(table_index) != 0 {
            let key_type = lua.get_type(-2);

            let value = match lua_to_json(lua, -1) {
                Ok(value) => value,
                Err(err) => {
                    lua.pop(2);
                    lua.pop(1);
                    return Err(err);
                }
            };

            match key_type {
                ty if ty == LuaType::Number as c_int => {
                    object_possible = false;

                    let number = lua.get_number(-2);

                    if !number.is_finite()
                        || number < 1.0
                        || number.fract() != 0.0
                        || number >= u64::MAX as f64
                    {
                        lua.pop(2);
                        lua.pop(1);

                        return Err("array keys must be positive integers".into());
                    }

                    array_entries.push((number as u64, value));
                }

                ty if ty == LuaType::String as c_int => {
                    array_possible = false;

                    let key = match lua_string(lua, -2) {
                        Ok(key) => key,
                        Err(err) => {
                            lua.pop(2);
                            lua.pop(1);
                            return Err(err);
                        }
                    };

                    object_entries.push((key, value));
                }

                _ => {
                    lua.pop(2);
                    lua.pop(1);

                    return Err("configuration table keys must be strings or integers".into());
                }
            }

            lua.pop(1);
        }

        lua.pop(1);

        if array_possible && !array_entries.is_empty() {
            array_entries.sort_by_key(|(key, _)| *key);

            for (i, (key, _)) in array_entries.iter().enumerate() {
                if *key != i as u64 + 1 {
                    return Err("array indices must be sequential starting at 1".into());
                }
            }

            return Ok(Value::Array(
                array_entries.into_iter().map(|(_, value)| value).collect(),
            ));
        }

        if object_possible && !object_entries.is_empty() {
            let mut object = Map::new();

            for (key, value) in object_entries {
                object.insert(key, value);
            }

            return Ok(Value::Object(object));
        }

        if array_entries.is_empty() && object_entries.is_empty() {
            return Ok(Value::Object(Map::new()));
        }

        Err("mixed array/object configuration tables are not supported".into())
    }
}
