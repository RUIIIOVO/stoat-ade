//! The native shells own opaque IDs. A stale ID never dereferences freed
//! memory, including when a view is destroyed while an OS callback is pending.
use crate::Mobile;
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use zeroize::{Zeroize, Zeroizing};

type Service = Arc<Mutex<Mobile>>;
static CLIENTS: LazyLock<Mutex<HashMap<usize, Service>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT: AtomicUsize = AtomicUsize::new(1);

fn create(dir: &str, name: &str) -> usize {
    if dir.is_empty() || !std::path::Path::new(dir).is_absolute() {
        return 0;
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut mobile = Mobile::new(dir.into(), name);
    mobile.account.load();
    let app = Arc::new(Mutex::new(mobile));
    let Ok(mut map) = CLIENTS.lock() else {
        return 0;
    };
    map.insert(id, app);
    id
}

fn call(id: usize, input: &str) -> Option<String> {
    let app = CLIENTS.lock().ok()?.get(&id)?.clone();
    let mut app = app.lock().ok()?;
    Some(app.call(input))
}

// Account secrets are transported separately from serializable snapshots.
// The sequence number also rejects late callbacks after another vault change.
const MAX_CREDENTIAL: usize = 1024;

fn account_value(id: usize, request: u64) -> Option<Zeroizing<String>> {
    let app = CLIENTS.lock().ok()?.get(&id)?.clone();
    app.lock().ok()?.account.value(request)
}

fn account_complete(id: usize, request: u64, success: bool, bytes: &[u8]) {
    let Some(app) = CLIENTS.lock().ok().and_then(|map| map.get(&id).cloned()) else {
        return;
    };
    if let Ok(mut mobile) = app.lock() {
        mobile.account_complete(request, success, bytes);
    }
}

fn destroy(id: usize) {
    let service = CLIENTS.lock().ok().and_then(|mut map| map.remove(&id));
    drop(service);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn stoat_mobile_new(dir: *const c_char, name: *const c_char) -> *mut c_void {
    if dir.is_null() || name.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        // SAFETY: both strings are NUL terminated and alive for this call.
        let dir = unsafe { CStr::from_ptr(dir) }.to_str().ok()?;
        let name = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
        Some(create(dir, name) as *mut c_void)
    })
    .ok()
    .flatten()
    .unwrap_or(ptr::null_mut())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn stoat_mobile_call(core: *mut c_void, input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: input is a NUL terminated UTF-8 JSON string from the caller.
        let input = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let output = call(core as usize, input)?;
        Some(CString::new(output).ok()?.into_raw())
    }))
    .ok()
    .flatten()
    .unwrap_or(ptr::null_mut())
}

#[unsafe(no_mangle)]
extern "C" fn stoat_mobile_account_value(core: *mut c_void, request: u64) -> *mut c_char {
    catch_unwind(|| {
        let mut data = account_value(core as usize, request)?;
        Some(CString::new(std::mem::take(&mut *data)).ok()?.into_raw())
    })
    .ok()
    .flatten()
    .unwrap_or(ptr::null_mut())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn stoat_mobile_account_complete(
    core: *mut c_void,
    request: u64,
    success: bool,
    bytes: *const u8,
    len: usize,
) {
    let _ = catch_unwind(|| {
        let valid = len <= MAX_CREDENTIAL && (len == 0 || !bytes.is_null());
        let value = if valid && len > 0 {
            // SAFETY: The native worker owns len readable bytes for this call.
            unsafe { std::slice::from_raw_parts(bytes, len) }
        } else {
            &[]
        };
        account_complete(core as usize, request, success && valid, value);
    });
}

#[unsafe(no_mangle)]
unsafe extern "C" fn stoat_mobile_free(result: *mut c_char) {
    if !result.is_null() {
        // SAFETY: result is an owned C string returned by this library, freed once.
        unsafe { CString::from_raw(result) }
            .into_bytes_with_nul()
            .zeroize();
    }
}

#[unsafe(no_mangle)]
extern "C" fn stoat_mobile_drop(core: *mut c_void) {
    let _ = catch_unwind(|| destroy(core as usize));
}

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use jni::{
        JNIEnv,
        objects::{GlobalRef, JByteArray, JObject, JString},
        sys::{jboolean, jbyteArray, jlong, jstring},
    };
    use std::sync::OnceLock;
    static APPLICATION: OnceLock<GlobalRef> = OnceLock::new();

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_stoat_mobile_NativeBridge_create(
        mut env: JNIEnv,
        _bridge: JObject,
        context: JObject,
        dir: JString,
        name: JString,
    ) -> jlong {
        catch_unwind(AssertUnwindSafe(|| {
            let vm = env.get_java_vm().ok()?;
            let global = env.new_global_ref(context).ok()?;
            APPLICATION.get_or_init(|| {
                // SAFETY: Kotlin passes the Application context, not an Activity.
                // Its global reference and VM both remain live until process exit.
                unsafe {
                    stoat_link::install_android_jni_context(
                        vm.get_java_vm_pointer().cast(),
                        global.as_obj().as_raw().cast(),
                    );
                }
                global
            });
            let dir: String = env.get_string(&dir).ok()?.into();
            let name: String = env.get_string(&name).ok()?.into();
            Some(create(&dir, &name) as jlong)
        }))
        .ok()
        .flatten()
        .unwrap_or(0)
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_stoat_mobile_NativeBridge_call(
        mut env: JNIEnv,
        _bridge: JObject,
        id: jlong,
        input: JString,
    ) -> jstring {
        catch_unwind(AssertUnwindSafe(|| {
            let mut input: String = env.get_string(&input).ok()?.into();
            let mut output = call(id as usize, &input)?;
            input.zeroize();
            let result = env.new_string(&output).ok()?.into_raw();
            output.zeroize();
            Some(result)
        }))
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            env.new_string("{}")
                .map(JString::into_raw)
                .unwrap_or(ptr::null_mut())
        })
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_stoat_mobile_NativeBridge_accountValue(
        env: JNIEnv,
        _bridge: JObject,
        id: jlong,
        request: jlong,
    ) -> jbyteArray {
        catch_unwind(AssertUnwindSafe(|| {
            let data = account_value(id as usize, request as u64)?;
            Some(env.byte_array_from_slice(data.as_bytes()).ok()?.into_raw())
        }))
        .ok()
        .flatten()
        .unwrap_or(ptr::null_mut())
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_stoat_mobile_NativeBridge_accountComplete(
        env: JNIEnv,
        _bridge: JObject,
        id: jlong,
        request: jlong,
        success: jboolean,
        bytes: JByteArray,
    ) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let data = env
                .get_array_length(&bytes)
                .ok()
                .filter(|size| (*size as usize) <= MAX_CREDENTIAL)
                .and_then(|_| env.convert_byte_array(&bytes).ok())
                .map(Zeroizing::new);
            account_complete(
                id as usize,
                request as u64,
                success != 0 && data.is_some(),
                data.as_ref().map_or(&[], |v| v.as_slice()),
            );
        }));
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_stoat_mobile_NativeBridge_destroy(
        _env: JNIEnv,
        _bridge: JObject,
        id: jlong,
    ) {
        let _ = catch_unwind(|| destroy(id as usize));
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    #[test]
    fn stale_handles_and_failed_utf8_do_not_address_other_clients() {
        let temp = tempfile::tempdir().unwrap();
        let dir = CString::new(temp.path().to_str().unwrap()).unwrap();
        let poll = c"{\"op\":\"poll\"}";
        // SAFETY: each call owns live, NUL-terminated inputs and frees its reply.
        unsafe {
            let id = stoat_mobile_new(dir.as_ptr(), c"手机 🦦".as_ptr());
            assert!(!id.is_null());
            let initial = stoat_mobile_call(id, poll.as_ptr());
            let json: serde_json::Value =
                serde_json::from_slice(CStr::from_ptr(initial).to_bytes()).unwrap();
            stoat_mobile_free(initial);
            assert_eq!(json["connection"], "unpaired");
            let bad = CString::new([0xff]).unwrap();
            assert!(stoat_mobile_call(id, bad.as_ptr()).is_null());
            stoat_mobile_drop(id);
            let other = stoat_mobile_new(dir.as_ptr(), c"phone".as_ptr());
            assert_ne!(id, other);
            assert!(stoat_mobile_call(id, poll.as_ptr()).is_null());
            stoat_mobile_drop(id);
            stoat_mobile_drop(other);
        }
    }
}
