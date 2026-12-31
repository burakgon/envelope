//! On Android the system says through Java whom to trust, so the check of
//! certificates has to know the app before the first connection. The Kotlin
//! part begins with this.

use jni::EnvUnowned;
use jni::errors::LogErrorAndDefault;
use jni::objects::{JClass, JObject};

/// `Trust.begin(context)`
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_burakgon_envelope_phone_Trust_begin<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    context: JObject<'local>,
) {
    env.with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
        .resolve::<LogErrorAndDefault>();
}
