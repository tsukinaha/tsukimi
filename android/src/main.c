/* Android entry shim for Tsukimi.
 *
 * Pixiewood requires an exposed `main(int, char**, char**)` that ends in
 * `g_application_run`. Meson's `android_exe_type: 'application'` links this
 * object together with the Rust staticlib into `libtsukimi.so`, which GTK's
 * Android runtime loads and invokes via `dlsym("main")`.
 */

int tsukimi_android_main (int argc, char **argv);

int
main (int   argc,
      char *argv[],
      char *envp[])
{
  (void) envp;
  return tsukimi_android_main (argc, argv);
}
