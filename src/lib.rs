mod convert;
mod custom;
mod lua;

use std::ffi::{CString, c_int};

use darklua_core::{
    Configuration, GeneratorParameters, LuaDialect, Options, Resources, rules::get_default_rules,
};

use crate::{
    convert::lua_to_json,
    lua::{Lua, LuaIndex, LuaSpecial, LuaState, LuaType},
};

const DARKLUA_META: &[u8] = b"DarkLua\0";

#[derive(Default)]
struct DarkLua {
    configuration: serde_json::Value,
}

extern "C" fn darklua_register(lua: &Lua) {
    unsafe {
        lua.create_meta_table_type(DARKLUA_META.as_ptr().cast(), LuaType::Userdata as c_int);

        // meta
        lua.push_c_function(darklua_tostring);
        lua.set_field(-2, c"__tostring".as_ptr().cast());
        lua.push_c_function(darklua_gc);
        lua.set_field(-2, c"__gc".as_ptr().cast());
        lua.push(-1);
        lua.set_field(-2, c"__index".as_ptr().cast());

        // api
        lua.push_c_function(darklua_run);
        lua.set_field(-2, c"run".as_ptr().cast());

        lua.pop(1);
    }
}

extern "C" fn darklua_new(state: *mut LuaState) -> c_int {
    unsafe {
        let lua = Lua::new(state);

        let configuration = if lua.is_type(1, LuaType::Table as c_int) {
            match lua_to_json(&lua, 1) {
                Ok(value) => {
                    let mut conf = match serde_json::from_value::<Configuration>(value.clone()) {
                        Ok(conf) => conf,
                        Err(e) => {
                            let err = CString::new(format!("failed to parse configuration: {e}"))
                                .unwrap();

                            lua.throw_error(err.as_ptr());
                            return 0;
                        }
                    };

                    conf = conf.with_lua_dialect(LuaDialect::Glua);

                    value
                }
                Err(e) => {
                    let err = CString::new(format!("failed to parse configuration: {e}")).unwrap();
                    lua.throw_error(err.as_ptr());
                    return 0;
                }
            }
        } else {
            let mut conf = Configuration::default();
            conf = conf.with_lua_dialect(LuaDialect::Glua);
            conf = conf.with_generator(GeneratorParameters::RetainLines);

            for rule in get_default_rules() {
                conf = conf.with_rule(rule);
            }

            match serde_json::to_value(conf) {
                Ok(value) => value,
                Err(e) => {
                    let err =
                        CString::new(format!("failed to serialize default configuration: {e}"))
                            .unwrap();

                    lua.throw_error(err.as_ptr());
                    return 0;
                }
            }
        };

        let ud = lua.new_userdata(std::mem::size_of::<DarkLua>() as u32) as *mut DarkLua;

        std::ptr::write(ud, DarkLua { configuration });

        lua.get_field(LuaIndex::Registry as c_int, DARKLUA_META.as_ptr().cast());
        lua.set_meta_table(-2);
    }

    1
}

extern "C" fn darklua_tostring(state: *mut LuaState) -> c_int {
    unsafe {
        let lua = Lua::new(state);
        lua.check_type(1, LuaType::Userdata as c_int);

        let value = "darklua";
        lua.push_string(value.as_ptr().cast(), value.len() as u32);
    }

    1
}

extern "C" fn darklua_gc(state: *mut LuaState) -> c_int {
    unsafe {
        let lua = Lua::new(state);
        lua.check_type(1, LuaType::Userdata as c_int);

        let ptr = lua.get_userdata(1) as *mut DarkLua;
        std::ptr::drop_in_place(ptr);
    }

    0
}

extern "C" fn darklua_run(state: *mut LuaState) -> c_int {
    unsafe {
        let lua = Lua::new(state);
        lua.check_type(1, LuaType::Userdata as c_int);
        lua.check_type(2, LuaType::String as c_int);

        let ptr = lua.get_userdata(1) as *mut DarkLua;

        let mut source_len = 0u32;
        let source = lua.get_string(2, &mut source_len);

        let source_str = match std::str::from_utf8(std::slice::from_raw_parts(
            source.cast::<u8>(),
            source_len as usize,
        )) {
            Ok(s) => s,
            Err(_) => {
                lua.throw_error(c"failed to convert string".as_ptr().cast());
                return 0;
            }
        };

        let resources = Resources::from_memory();

        if resources.write("main.lua", source_str.as_ref()).is_err() {
            lua.throw_error(c"failed to write a resource".as_ptr().cast());
            return 0;
        }

        let configuration =
            match serde_json::from_value::<Configuration>((*ptr).configuration.clone()) {
                Ok(config) => config,
                Err(_) => {
                    lua.throw_error(c"failed to reconstruct configuration".as_ptr());
                    return 0;
                }
            };

        let mut options = Options::new("input");
        options = options.with_configuration(configuration);

        if darklua_core::process(&resources, options).is_err() {
            lua.throw_error(c"failed to process source".as_ptr().cast());
            return 0;
        }

        let output = match resources.get("main.lua") {
            Ok(s) => s,
            Err(_) => {
                lua.throw_error(c"failed to retrieve output from resources".as_ptr().cast());
                return 0;
            }
        };

        lua.push_string(output.as_ptr().cast(), output.len() as u32);
    }

    1
}

#[unsafe(no_mangle)]
extern "C" fn gmod13_open(state: *mut LuaState) -> c_int {
    unsafe {
        let lua = Lua::new(state);
        darklua_register(&lua);

        lua.push_special(LuaSpecial::Global as c_int);

        lua.create_table();
        lua.push_c_function(darklua_new);
        lua.set_field(-2, c"new".as_ptr().cast());
        lua.set_field(-2, c"darklua".as_ptr().cast());

        lua.pop(1);
    }

    0
}

#[unsafe(no_mangle)]
extern "C" fn gmod13_close(_: *mut LuaState) -> c_int {
    0
}
