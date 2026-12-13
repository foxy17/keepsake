using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.Cryptography;
using System.Windows.Forms;

[assembly: AssemblyTitle("Keepsake")]
[assembly: AssemblyProduct("Keepsake")]

static class Keepsake {
    // Publish a complete runtime atomically so simultaneous launches cannot see partial DLLs.
    static string Unpack() {
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("Keepsake.zip"))
        using (var sha = SHA256.Create()) {
            var key = BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "");
            var root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                                    "Keepsake", "runtime");
            var dest = Path.Combine(root, key);
            var exe = Path.Combine(dest, "Keepsake-windows-x64", "Keepsake.exe");
            if (!Directory.Exists(dest)) {
                var stage = Path.Combine(root, Guid.NewGuid().ToString("N"));
                Directory.CreateDirectory(stage);
                try {
                    stream.Position = 0;
                    using (var zip = new ZipArchive(stream))
                        zip.ExtractToDirectory(stage);
                    try { Directory.Move(stage, dest); }
                    catch (IOException) { if (!File.Exists(exe)) throw; }
                } finally {
                    if (Directory.Exists(stage)) Directory.Delete(stage, true);
                }
            }
            return exe;
        }
    }

    [STAThread]
    static int Main(string[] args) {
        try {
            var cmd = Environment.CommandLine;
            int end = cmd.StartsWith("\"") ? cmd.IndexOf('"', 1) + 1 : cmd.IndexOfAny(new[] {' ', '\t'});
            var start = new ProcessStartInfo(Unpack(), end < 0 ? "" : cmd.Substring(end).TrimStart());
            start.UseShellExecute = false;
            start.CreateNoWindow = args.Length == 0;
            start.RedirectStandardError = start.CreateNoWindow;
            var legacy = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "data");
            if (File.Exists(Path.Combine(legacy, "photofinder.db")) &&
                String.IsNullOrEmpty(Environment.GetEnvironmentVariable("PHOTOFINDER_DATA_DIR")))
                start.EnvironmentVariables["PHOTOFINDER_DATA_DIR"] = legacy;
            using (var app = Process.Start(start)) {
                var error = start.RedirectStandardError ? app.StandardError.ReadToEnd() : null;
                app.WaitForExit();
                if (error != null && app.ExitCode != 0)
                    throw new Exception(String.IsNullOrWhiteSpace(error) ? "Keepsake exited unexpectedly." : error);
                return app.ExitCode;
            }
        } catch (Exception error) {
            MessageBox.Show(error.Message, "Keepsake could not start", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }
}
