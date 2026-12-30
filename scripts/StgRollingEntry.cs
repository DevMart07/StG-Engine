using System;
using System.Diagnostics;
using System.IO;
using System.Windows.Forms;

internal static class StgRollingEntry {
    [STAThread]
    private static int Main(string[] args) {
        try {
            bool check = args.Length == 1 && args[0] == "--check";
            if (args.Length != 0 && !check)
                throw new ArgumentException("Use this entry point without arguments, or with --check.");
            string root = AppDomain.CurrentDomain.BaseDirectory;
            string directory = Path.Combine(root, @"releases\StG-Engine-0.1.0-dev.3");
            string launcher = Path.Combine(directory, "stg-launcher.exe");
            string engine = Path.Combine(directory, "stg-engine.exe");
            foreach (var path in new[] { root, Path.Combine(root, "releases"), directory, launcher, engine }) {
                if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
                    throw new IOException("Unexpected link in the rolling StG installation: " + path);
            }
            if (!FileVersionInfo.GetVersionInfo(launcher).ProductName.StartsWith("StG Engine", StringComparison.Ordinal))
                throw new IOException("The rolling launcher is not a recognised StG Engine version.");
            if (check) {
                Console.WriteLine(launcher);
                return 0;
            }
            var start = new ProcessStartInfo(launcher) {
                UseShellExecute = false,
                WorkingDirectory = directory
            };
            using (var child = Process.Start(start)) {
                if (child == null) throw new IOException("The rolling launcher could not start.");
            }
            return 0;
        } catch (Exception error) {
            if (args.Length == 0) MessageBox.Show(error.Message, "StG Engine", MessageBoxButtons.OK, MessageBoxIcon.Error);
            else Console.Error.WriteLine(error.Message);
            return 1;
        }
    }
}
