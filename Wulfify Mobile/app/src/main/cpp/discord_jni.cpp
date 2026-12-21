// The bridge between Wulfify (Kotlin, DiscordPresence.kt) and Discord's Social SDK (C++).
// Rich Presence on Android needs no sign-in here: the SDK talks to the Discord app on the phone.
// Every function is called from the same thread (the "discord" thread in DiscordPresence.kt).
#define DISCORDPP_IMPLEMENTATION
#include "discordpp.h"

#include <jni.h>
#include <android/log.h>
#include <memory>
#include <string>

static std::shared_ptr<discordpp::Client> g_client;
static uint64_t g_app = 0;
// What Discord answered to the last status update, shown in Settings > Discord.
static std::string g_last = "Waiting for a song";
// 2 = Listening. If Discord refuses it for this application, fall back to 0 = Playing.
static int g_type = 2;

static void logi(const std::string& m) { __android_log_print(ANDROID_LOG_INFO, "WulfifyDiscord", "%s", m.c_str()); }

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
                                                  jlong start_ms, jlong end_ms, jstring cover, jstring button_url) {
    if (!g_client) return;
    std::string t = jstr(env, title);
    std::string a = jstr(env, artist);
    std::string al = jstr(env, album);
    std::string c = jstr(env, cover);
    std::string bu = jstr(env, button_url);

    discordpp::Activity act;
    // 2 = Listening ("Listening to ..."), as on the desktop app.
    act.SetType(static_cast<discordpp::ActivityTypes>(g_type));
    // 2 = show the song title (details) in the status line, as on the desktop app.
    act.SetStatusDisplayType(static_cast<discordpp::StatusDisplayTypes>(2));
    // Without a name the SDK shows "Game". The status line shows the song title (details) where Discord
    // supports it, otherwise "Listening to Wulfify".
    act.SetName("Wulfify");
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

    int sent_type = g_type;
    // "Find on Spotify": opens a Spotify search for the song (other people see it, not you).
    if (!bu.empty()) {
        discordpp::ActivityButton b;
        b.SetLabel("Find on Spotify");
        b.SetUrl(bu);
        act.AddButton(b);
    }

    g_client->UpdateRichPresence(act, [sent_type](discordpp::ClientResult r) {
        if (r.Successful()) {
            g_last = sent_type == 2 ? "Discord accepted the status (Listening)" : "Discord accepted the status (shown as Playing)";
        } else {
            std::string err = r.Error();
            g_last = "Discord refused the status (" + std::to_string(r.ErrorCode()) + "): " + err;
            if (sent_type == 2) { g_type = 0; g_last += " (trying again as Playing)"; }
        }
        logi(g_last);
    });
}

extern "C" JNIEXPORT void JNICALL
Java_com_wulfify_mobile_DiscordPresence_nativeClear(JNIEnv*, jobject) {
    if (g_client) g_client->ClearRichPresence();
}

extern "C" JNIEXPORT void JNICALL
Java_com_wulfify_mobile_DiscordPresence_nativeTick(JNIEnv*, jobject) {
    discordpp::RunCallbacks();
}

// What Discord last answered, and the activity type in use (for Settings > Discord and retries).
extern "C" JNIEXPORT jstring JNICALL
Java_com_wulfify_mobile_DiscordPresence_nativeLast(JNIEnv* env, jobject) {
    return env->NewStringUTF(g_last.c_str());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_wulfify_mobile_DiscordPresence_nativeType(JNIEnv*, jobject) {
    return g_type;
}
