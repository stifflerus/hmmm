//! The one function the Android app calls.

use jni::objects::JClass;
use jni::sys::{jint, jstring};
use jni::JNIEnv;

/// Returns the report of step `n`, or null after the last step.
#[no_mangle]
pub extern "system" fn Java_org_hmmm_androidtest_MainActivity_runStep(
    env: JNIEnv,
    _class: JClass,
    n: jint,
) -> jstring {
    crate::run_step(n as usize)
        .and_then(|report| env.new_string(report).ok())
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}
