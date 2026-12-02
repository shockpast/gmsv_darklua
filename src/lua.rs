use std::ffi::{c_char, c_int, c_void};

macro_rules! vfuncs {
    (
        $(
            $name:ident : $index:literal
            ($($arg:ident : $arg_ty:ty),*)
            -> $ret:ty
        ),* $(,)?
    ) => {
        $(
            #[allow(clippy::missing_safety_doc)]
            pub unsafe fn $name(&self, $($arg: $arg_ty),*) -> $ret {
                unsafe {
                    let vtable = *(self.ptr as *const *const *const c_void);

                    let func: unsafe extern "C" fn(
                        *mut c_void,
                        $($arg_ty),*
                    ) -> $ret = std::mem::transmute(*vtable.add($index));

                    func(self.ptr, $($arg),*)
                }
            }
        )*
    };
}

#[allow(dead_code)]
pub enum LuaSpecial {
    Global,
    Environment,
    Registry,
}

#[allow(dead_code)]
pub enum LuaIndex {
    Registry = -10000,
    Environment = -10001,
    Global = -10002,
}

#[allow(dead_code)]
pub enum LuaType {
    None = -1,
    Nil,
    Boolean,
    LightUserdata,
    Number,
    String,
    Table,
    Function,
    Userdata,
    Thread,
}

type CFunc = unsafe extern "C" fn(*mut LuaState) -> c_int;

#[repr(C)]
pub struct LuaState {
    _padding: [u8; 69], // 69!!!
    pub base: *mut c_void,
}

pub struct Lua {
    ptr: *mut c_void,
}

impl Lua {
    #[allow(clippy::missing_safety_doc)]
    pub unsafe fn new(state: *mut LuaState) -> Self {
        unsafe { Self { ptr: (*state).base } }
    }

    vfuncs! {
        top: 0() -> c_int,
        push: 1(index: c_int) -> (),
        pop: 2(amount: c_int) -> (),
        get_table: 3(index: c_int) -> (),
        get_field: 4(index: c_int, name: *const c_char) -> (),
        set_field: 5(index: c_int, name: *const c_char) -> (),
        create_table: 6() -> (),
        set_table: 7(index: c_int) -> (),
        set_meta_table: 8(index: c_int) -> (),
        get_meta_table: 9(index: c_int) -> bool,
        call: 10(args: c_int, results: c_int) -> (),
        pcall: 11(args: c_int, results: c_int, error_func: c_int) -> c_int,
        equal: 12(a: c_int, b: c_int) -> c_int,
        raw_equal: 13(a: c_int, b: c_int) -> c_int,
        insert: 14(index: c_int) -> (),
        remove: 15(index: c_int) -> (),
        next: 16(index: c_int) -> c_int,
        new_userdata: 17(size: u32) -> *mut c_void,
        throw_error: 18(message: *const c_char) -> (),
        check_type: 19(index: c_int, ty: c_int) -> (),
        arg_error: 20(arg: c_int, message: *const c_char) -> (),
        raw_get: 21(index: c_int) -> (),
        raw_set: 22(index: c_int) -> (),
        get_string: 23(index: c_int, out_len: *mut u32) -> *const c_char,
        get_number: 24(index: c_int) -> f64,
        get_bool: 25(index: c_int) -> bool,
        get_c_function: 26(index: c_int) -> *const c_void,
        get_userdata: 27(index: c_int) -> *mut c_void,
        push_nil: 28() -> (),
        push_string: 29(value: *const c_char, len: u32) -> (),
        push_number: 30(value: f64) -> (),
        push_bool: 31(value: bool) -> (),
        push_c_function: 32(value: CFunc) -> (),
        push_c_closure: 33(value: *const c_void, upvalues: c_int) -> (),
        push_userdata: 34(value: *mut c_void) -> (),
        reference_create: 35() -> c_int,
        reference_free: 36(reference: c_int) -> (),
        reference_push: 37(reference: c_int) -> (),
        push_special: 38(ty: c_int) -> (),
        is_type: 39(index: c_int, ty: c_int) -> bool,
        get_type: 40(index: c_int) -> c_int,
        get_type_name: 41(ty: c_int) -> *const c_char,
        create_meta_table_type: 42(name: *const c_char, ty: c_int) -> (),
        check_string: 43(index: c_int) -> *const c_char,
        check_number: 44(index: c_int) -> f64,
    }
}
