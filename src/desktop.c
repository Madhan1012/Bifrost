#include <gtk/gtk.h>
#include <webkit/webkit.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    const char *url;
    const char *title;
    int width;
    int height;
} WindowConfig;

static gboolean on_decide_destination(
    WebKitDownload *download,
    const char *suggested_filename,
    gpointer user_data
) {
    (void)user_data;
    const char *dl_dir = g_get_user_special_dir(G_USER_DIRECTORY_DOWNLOAD);
    if (!dl_dir || !*dl_dir) {
        dl_dir = g_get_home_dir();
    }
    const char *fname = (suggested_filename && *suggested_filename)
        ? suggested_filename
        : "code-diagram-export";

    char *path = g_build_filename(dl_dir, fname, NULL);
    webkit_download_set_destination(download, path);
    webkit_download_set_allow_overwrite(download, TRUE);
    g_free(path);
    return TRUE;
}

static void on_download_started(
    WebKitNetworkSession *session,
    WebKitDownload *download,
    gpointer user_data
) {
    (void)session;
    (void)user_data;
    g_signal_connect(download, "decide-destination", G_CALLBACK(on_decide_destination), NULL);
}

static void on_activate(GtkApplication *app, gpointer user_data) {
    WindowConfig *cfg = (WindowConfig *)user_data;

    GtkWidget *window = gtk_application_window_new(app);
    gtk_window_set_title(GTK_WINDOW(window), cfg->title ? cfg->title : "Code Diagram");
    gtk_window_set_default_size(GTK_WINDOW(window), cfg->width > 0 ? cfg->width : 1380,
                                cfg->height > 0 ? cfg->height : 860);

    WebKitNetworkSession *session = webkit_network_session_get_default();
    g_signal_connect(session, "download-started", G_CALLBACK(on_download_started), NULL);

    GtkWidget *webview = webkit_web_view_new();
    WebKitSettings *settings = webkit_web_view_get_settings(WEBKIT_WEB_VIEW(webview));
    webkit_settings_set_enable_developer_extras(settings, FALSE);
    webkit_settings_set_enable_smooth_scrolling(settings, TRUE);

    webkit_web_view_load_uri(WEBKIT_WEB_VIEW(webview), cfg->url);

    gtk_window_set_child(GTK_WINDOW(window), webview);
    gtk_window_present(GTK_WINDOW(window));
}

int cd_open_desktop_window(const char *url, const char *title, int width, int height) {
    WindowConfig cfg;
    cfg.url = url;
    cfg.title = title;
    cfg.width = width;
    cfg.height = height;

    GtkApplication *app = gtk_application_new(
        "dev.codediagram.engine",
        G_APPLICATION_NON_UNIQUE
    );
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &cfg);

    int status = g_application_run(G_APPLICATION(app), 0, NULL);
    g_object_unref(app);
    return status;
}
