// The bridge between Wulfify (Kotlin, DiscordPresence.kt) and Discord's Social SDK (C++).
// Rich Presence on Android needs no sign-in here: the SDK talks to the Discord app on the phone.
// Every function is called from the same thread (the "discord" thread in DiscordPresence.kt).
#define DISCORDPP_IMPLEMENTATION
#include "discordpp.h"

#include <jni.h>
#include <memory>
#include <string>

static std::shared_ptr<discordpp::Client> g_client;
static uint64_t g_app = 0;

static std::string jstr(JNIEnv* env, jstring s) {
    if (s == nullptr) return std::string();
    const char* c = env->GetStringUTFChars(s, nullptr);
    std::string out(c != nullptr ? c : "");
    if (c != nullptr) env->ReleaseStringUTFChars(s, c);
    return out;
}

extern "C" JNIEXPORT void JNICALL
Java_com_wulfify_mobile_DiscordPresence_nativeInit(JNIEnv*, jobject, jlong app) {
    if (!g_client) g_client = std::make_shared<discordpp::Client>();
    uint64_t id = static_cast<uint64_t>(app);
    if (id != g_app) {
        g_app = id;
        g_client->SetApplicationId(id);
    }
}

extern "C" JNIEXPORT void JNICALL
Java_com_wulfify_mobile_DiscordPresence_nativeSet(JNIEnv* env, jobject, jstring title, jstring artist, jstring album,
                                                  jlong start_ms, jlong end_ms, jstring cover) {
    if (!g_client) return;
    std::string t = jstr(env, title);
    std::string a = jstr(env, artist);
    std::string al = jstr(env, album);
    std::string c = jstr(env, cover);

    discordpp::Activity act;
    // 2 = Listening ("Listening to ..."), as on the desktop app.
    act.SetType(static_cast<discordpp::ActivityTypes>(2));
    // 2 = show the song title (details) in the status line, as on the desktop app.
    act.SetStatusDisplayType(static_cast<discordpp::StatusDisplayTypes>(2));
    act.SetDetails(t);
    act.SetState(a);

    discordpp::ActivityTimestamps ts;
    ts.SetStart(static_cast<uint64_t>(start_ms));
    ts.SetEnd(static_cast<uint64_t>(end_ms));
    act.SetTimestamps(ts);

    if (!c.empty()) {
        discordpp::ActivityAssets assets;
        assets.SetLargeImage(c);
        if (al.size() >= 2) assets.SetLargeText(al);
        act.SetAssets(assets);
    }

    g_client->UpdateRichPresence(act, [](discordpp::ClientResult) {});
}

extern "C" JNIEXPORT void JNICALL
Java_com_wulfify_mobile_DiscordPresence_nativeClear(JNIEnv*, jobject) {
    if (g_client) g_client->ClearRichPresence();
}

extern "C" JNIEXPORT void JNICALL
Java_com_wulfify_mobile_DiscordPresence_nativeTick(JNIEnv*, jobject) {
    discordpp::RunCallbacks();
}
