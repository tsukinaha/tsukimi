/* Android entry shim for Tsukimi.
 *
 * Pixiewood requires an exposed `main(int, char**, char**)` that ends in
 * `g_application_run`. Meson's `android_exe_type: 'application'` links this
 * object together with the Rust staticlib into `libtsukimi.so`, which GTK's
 * Android runtime loads and invokes via `dlsym("main")`.
 */

#if defined(__has_include) && __has_include(<libintl.h>)
#include <libintl.h>

/* proxy-libintl exposes prefixed symbols (e.g. libintl_gettext) via macros in
 * <libintl.h>, whereas Rust's gettext-sys links against unprefixed ABI names.
 * Forward unprefixed symbols to the <libintl.h> targets whenever remapped.
 */
#ifdef gettext
static inline char *tsukimi_shim_gettext (const char *s) { return gettext (s); }
#undef gettext
char *gettext (const char *s) { return tsukimi_shim_gettext (s); }
#endif

#ifdef dgettext
static inline char *tsukimi_shim_dgettext (const char *d, const char *s) { return dgettext (d, s); }
#undef dgettext
char *dgettext (const char *d, const char *s) { return tsukimi_shim_dgettext (d, s); }
#endif

#ifdef dcgettext
static inline char *tsukimi_shim_dcgettext (const char *d, const char *s, int c) { return dcgettext (d, s, c); }
#undef dcgettext
char *dcgettext (const char *d, const char *s, int c) { return tsukimi_shim_dcgettext (d, s, c); }
#endif

#ifdef ngettext
static inline char *tsukimi_shim_ngettext (const char *s1, const char *s2, unsigned long n) { return ngettext (s1, s2, n); }
#undef ngettext
char *ngettext (const char *s1, const char *s2, unsigned long n) { return tsukimi_shim_ngettext (s1, s2, n); }
#endif

#ifdef dngettext
static inline char *tsukimi_shim_dngettext (const char *d, const char *s1, const char *s2, unsigned long n) { return dngettext (d, s1, s2, n); }
#undef dngettext
char *dngettext (const char *d, const char *s1, const char *s2, unsigned long n) { return tsukimi_shim_dngettext (d, s1, s2, n); }
#endif

#ifdef dcngettext
static inline char *tsukimi_shim_dcngettext (const char *d, const char *s1, const char *s2, unsigned long n, int c) { return dcngettext (d, s1, s2, n, c); }
#undef dcngettext
char *dcngettext (const char *d, const char *s1, const char *s2, unsigned long n, int c) { return tsukimi_shim_dcngettext (d, s1, s2, n, c); }
#endif

#ifdef bindtextdomain
static inline char *tsukimi_shim_bindtextdomain (const char *d, const char *dir) { return bindtextdomain (d, dir); }
#undef bindtextdomain
char *bindtextdomain (const char *d, const char *dir) { return tsukimi_shim_bindtextdomain (d, dir); }
#endif

#ifdef textdomain
static inline char *tsukimi_shim_textdomain (const char *d) { return textdomain (d); }
#undef textdomain
char *textdomain (const char *d) { return tsukimi_shim_textdomain (d); }
#endif

#ifdef bind_textdomain_codeset
static inline char *tsukimi_shim_bind_textdomain_codeset (const char *d, const char *cs) { return bind_textdomain_codeset (d, cs); }
#undef bind_textdomain_codeset
char *bind_textdomain_codeset (const char *d, const char *cs) { return tsukimi_shim_bind_textdomain_codeset (d, cs); }
#endif
#endif

int tsukimi_android_main (int argc, char **argv);

int
main (int   argc,
      char *argv[],
      char *envp[])
{
  (void) envp;
  return tsukimi_android_main (argc, argv);
}
