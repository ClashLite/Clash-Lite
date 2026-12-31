#include <jni.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>

// Concord fcd534e1, bins/android/src/abi.rs and crates/ffi/src/abi.rs.
typedef struct {
    void *context;
    bool (*protect)(void*, int32_t);
    int32_t (*uid)(void*, int32_t, const char*, const char*);
    size_t (*package)(void*, int32_t, uint8_t*, size_t);
    void (*release)(void*);
} Host;
extern int32_t concord_start(void (*)(void*), void*);
extern int32_t concord_set_platform_host(const Host*);
extern uint64_t concord_open_callback(bool (*)(void*,const uint8_t*,size_t),void*,void (*)(void*));
extern int32_t concord_send(uint64_t,const uint8_t*,size_t);
extern void concord_close(uint64_t);
extern uint64_t concord_adopt_fd(int32_t);

static JavaVM *vm;
typedef struct { jobject owner; jmethodID method, resolve_uid, resolve_package; } Ref;
JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *v, void *unused) {
    vm = v;
    return JNI_VERSION_1_6;
}
// A callback may arrive on an ART thread or on a Rust worker.
static JNIEnv *attach(bool *detach) {
    JNIEnv *env = NULL;
    *detach = (*vm)->GetEnv(vm,(void**)&env,JNI_VERSION_1_6) == JNI_EDETACHED;
    if (*detach && (*vm)->AttachCurrentThreadAsDaemon(vm,&env,NULL) != JNI_OK) return NULL;
    return env;
}
static bool finish(JNIEnv *env, bool detach, bool ok) {
    if ((*env)->ExceptionCheck(env)) { (*env)->ExceptionClear(env); ok = false; }
    if (detach) (*vm)->DetachCurrentThread(vm);
    return ok;
}
static void release(void *ptr) {
    Ref *ref = ptr;
    bool detach;
    JNIEnv *env = attach(&detach);
    if (env) {
        (*env)->DeleteGlobalRef(env,ref->owner);
        finish(env,detach,true);
    }
    free(ref);
}
static Ref *retain(JNIEnv *env, jobject obj, const char *name, const char *type) {
    jmethodID method = (*env)->GetMethodID(env,(*env)->GetObjectClass(env,obj),name,type);
    if (!method) return NULL;
    Ref *r = malloc(sizeof *r);
    if (!r) return NULL;
    r->method = method;
    r->owner = (*env)->NewGlobalRef(env,obj);
    if (!r->owner) { free(r); return NULL; }
    return r;
}
static bool protect(void *ptr, int32_t fd) {
    Ref *r = ptr;
    bool detach;
    JNIEnv *env = attach(&detach);
    if (!env) return false;
    return finish(env,detach,(*env)->CallBooleanMethod(env,r->owner,r->method,fd));
}
// Concord 只传入数字套接字地址。线程来自 Rust 时及时释放 JNI 局部引用。
static int32_t uid(void *ctx,int32_t protocol,const char *source,const char *target) {
    Ref *r = ctx;
    bool detach;
    JNIEnv *env = attach(&detach);
    if (!env) return -1;
    jint result = -1;
    jstring local = (*env)->NewStringUTF(env,source);
    jstring remote = local ? (*env)->NewStringUTF(env,target) : NULL;
    if (remote) result = (*env)->CallIntMethod(env,r->owner,r->resolve_uid,protocol,local,remote);
    if (local) (*env)->DeleteLocalRef(env,local);
    if (remote) (*env)->DeleteLocalRef(env,remote);
    return finish(env,detach,true) ? result : -1;
}
static size_t package_name(void *ctx,int32_t uid,uint8_t *buf,size_t size) {
    Ref *r = ctx;
    bool detach;
    JNIEnv *env = attach(&detach);
    if (!env) return 0;
    size_t length = 0;
    jbyteArray name = (*env)->CallObjectMethod(env,r->owner,r->resolve_package,uid);
    if (!(*env)->ExceptionCheck(env) && name) {
        length = (*env)->GetArrayLength(env,name);
        if (length && length <= size)
            (*env)->GetByteArrayRegion(env,name,0,(jsize)length,(jbyte*)buf);
        (*env)->DeleteLocalRef(env,name);
    }
    return finish(env,detach,true) ? length : 0;
}
static bool deliver(void *ptr,const uint8_t *data,size_t length) {
    if (length > 8*1024*1024) return false;
    Ref *r = ptr;
    bool detach;
    JNIEnv *env = attach(&detach);
    if (!env) return false;
    jbyteArray bytes = (*env)->NewByteArray(env,(jsize)length);
    if (bytes) {
        (*env)->SetByteArrayRegion(env,bytes,0,(jsize)length,(const jbyte*)data);
        (*env)->CallVoidMethod(env,r->owner,r->method,bytes);
        (*env)->DeleteLocalRef(env,bytes);
    }
    return finish(env,detach,bytes != NULL);
}
#define JNI(name) Java_app_clashlite_android_Concord_##name
JNIEXPORT jlong JNICALL JNI(open)(JNIEnv *env,jobject obj) {
    if (concord_start(NULL,NULL) != 0) return 0;
    Ref *platform = retain(env,obj,"protectSocket","(I)Z");
    if (!platform) return 0;
    jclass type = (*env)->GetObjectClass(env,obj);
    platform->resolve_uid = (*env)->GetMethodID(env,type,"resolveUid","(ILjava/lang/String;Ljava/lang/String;)I");
    if (platform->resolve_uid)
        platform->resolve_package = (*env)->GetMethodID(env,type,"resolvePackage","(I)[B");
    if (!platform->resolve_uid || !platform->resolve_package) {
        (*env)->DeleteGlobalRef(env,platform->owner);
        free(platform);
        return 0;
    }
    Host host = {platform,protect,uid,package_name,release};
    if (concord_set_platform_host(&host) != 0) return 0;
    Ref *sink = retain(env,obj,"receive","([B)V");
    uint64_t id = sink ? concord_open_callback(deliver,sink,release) : 0;
    if (!id) concord_set_platform_host(NULL);
    return (jlong)id;
}
JNIEXPORT jboolean JNICALL JNI(send)(JNIEnv *env,jobject obj,jlong id,jbyteArray data) {
    jsize len = (*env)->GetArrayLength(env,data);
    jbyte *bytes = (*env)->GetByteArrayElements(env,data,NULL);
    if (!bytes) return JNI_FALSE;
    int result = concord_send(id,(const uint8_t*)bytes,len);
    (*env)->ReleaseByteArrayElements(env,data,bytes,JNI_ABORT);
    return result != 0;
}
JNIEXPORT jlong JNICALL JNI(adopt)(JNIEnv *env,jobject obj,jint fd) { return concord_adopt_fd(fd); }
JNIEXPORT void JNICALL JNI(closeSession)(JNIEnv *env,jobject obj,jlong session) {
    concord_close(session);
    concord_set_platform_host(NULL);
}
