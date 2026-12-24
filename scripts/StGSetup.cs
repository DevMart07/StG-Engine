// Private setup helper. The payload allowlist is a compiler resource, never an input from the destination.
using System;
using System.IO;
using System.Linq;
using System.Diagnostics;
using System.Net;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using Microsoft.Win32;

static class StGSetup {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    class Subject {
        public int size = Marshal.SizeOf(typeof(Subject));
        public string path;
        public IntPtr handle, known;
    }
    [StructLayout(LayoutKind.Sequential)]
    class Trust {
        public int size = Marshal.SizeOf(typeof(Trust));
        public IntPtr policy, sip;
        public int ui = 2, revoke = 1, choice = 1;
        public IntPtr file;
        public int action;
        public IntPtr state, url;
        public int flags = 0x80, context;
        public IntPtr signature;
    }
    [DllImport("wintrust.dll", ExactSpelling=true)]
    static extern int WinVerifyTrust(IntPtr window, ref Guid action, Trust trust);

    static void MicrosoftPackage(string path) {
        var action = new Guid("00AAC56B-CD44-11d0-8CC2-00C04FC295EE");
        var subject = new Subject { path = path };
        var ptr = Marshal.AllocHGlobal(subject.size);
        Marshal.StructureToPtr(subject, ptr, false);
        try {
            if (WinVerifyTrust(new IntPtr(-1), ref action, new Trust { file = ptr }) != 0)
                throw new IOException("Windows could not verify the Microsoft installer.");
            using (var cert = new X509Certificate2(X509Certificate.CreateFromSignedFile(path)))
                if (cert.GetNameInfo(X509NameType.SimpleName, false) != "Microsoft Corporation")
                    throw new IOException("Unexpected package publisher.");
        } finally {
            Marshal.DestroyStructure(ptr, typeof(Subject));
            Marshal.FreeHGlobal(ptr);
        }
    }

    static bool WebView() {
        const string key = @"\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
        return new[] { @"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node", @"HKEY_CURRENT_USER\Software" }
            .Any(root => {
                Version v;
                return Version.TryParse(Registry.GetValue(root + key, "pv", "") as string, out v)
                    && v.Major > 0;
            });
    }
    static bool VisualCpp() {
        return new[] { "msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll" }.All(name => {
            var path = Path.Combine(Environment.SystemDirectory, name);
            if (!File.Exists(path)) return false;
            var v = FileVersionInfo.GetVersionInfo(path);
            return new Version(v.FileMajorPart, v.FileMinorPart, v.FileBuildPart) >= new Version(14,52,37025);
        });
    }
    static void Require(string product, Func<bool> installed, string url, string args) {
        if (installed()) { Console.WriteLine(product + " detected"); return; }
        Console.WriteLine("Installing " + product + " from Microsoft...");
        string path = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, Guid.NewGuid() + ".exe");
        ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
        try {
            using (var client = new WebClient()) client.DownloadFile(url, path);
            using (File.Open(path, FileMode.Open, FileAccess.Read, FileShare.Read)) {
                MicrosoftPackage(path);
                using (var p = Process.Start(new ProcessStartInfo(path, args) { UseShellExecute = true })) {
                    p.WaitForExit();
                    if (p.ExitCode == 3010 || p.ExitCode == 1641)
                        throw new IOException("Restart Windows and run setup again.");
                    if (p.ExitCode != 0 || !installed())
                        throw new IOException(product + " was not confirmed. Exit " + p.ExitCode);
                }
            }
        } finally { File.Delete(path); }
    }

    static string Hash(string file) {
        using (var stream = File.OpenRead(file))
        using (var sha = SHA256.Create())
            return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "");
    }
    static void Safe(string path) {
        for (; path != null; path = Path.GetDirectoryName(path)) {
            try {
                if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
                    throw new IOException("Choose a location without links or junctions.");
            } catch (FileNotFoundException) {} catch (DirectoryNotFoundException) {}
        }
    }
    static int Run(string mode, string root, string selection) {
        root = Path.GetFullPath(root).TrimEnd('\\');
        if (root.Length < 4 || root.Length > 165 || root.StartsWith(@"\\") || root.Substring(2).Contains(":"))
            throw new IOException("Choose a short local folder.");
        Safe(root);
        var drive = new DriveInfo(Path.GetPathRoot(root));
        if (drive.DriveType != DriveType.Fixed) throw new IOException("Choose a fixed local drive.");
        string src = AppDomain.CurrentDomain.BaseDirectory;
        string marker = Path.Combine(root, ".stg-owner");
        string lease = Path.Combine(root, ".stg-install.lock");
        string legacyLease = Path.Combine(root, ".vodka-install.lock");
        string legacyPortable = Path.Combine(root, "vodka-portable.txt");
        Safe(legacyLease);
        Safe(legacyPortable);
        Safe(lease);
        string journal = Path.Combine(root, ".stg-repair");
        const string owner = "StG Engine 0.1.0-dev.14";
        bool remove = mode == "remove";
        Safe(marker);
        Safe(journal);

        // A release may explicitly accept an earlier owned setup. Never adopt developer folders.
        string installed = File.Exists(marker) ? File.ReadAllText(marker) : null;
        bool upgrade = !remove && (installed == "StG Engine 0.1.0-dev.8A" || installed == "StG Engine 0.1.0-dev.8B" || installed == "StG Engine 0.1.0-dev.8C" || installed == "StG Engine 0.1.0-dev.8D" || installed == "StG Engine 0.1.0-dev.9" || installed == "StG Engine 0.1.0-dev.10" || installed == "StG Engine 0.1.0-dev.11" || installed == "StG Engine 0.1.0-dev.11.1" || installed == "StG Engine 0.1.0-dev.11.2" || installed == "StG Engine 0.1.0-dev.12" || installed == "StG Engine 0.1.0-dev.12.1" || installed == "StG Engine 0.1.0-dev.13" || installed == "StG Engine 0.1.0-dev.13.1") && installed != owner;
        // A numbered rollback slot only has meaning for one ordered payload.
        string stamp = Path.Combine(journal, "payload-id");
        Safe(stamp);
        if (installed != null ? installed != owner && !upgrade :
            remove || (Directory.Exists(root) && Directory.EnumerateFileSystemEntries(root).Any(p => p != lease && p != legacyLease)))
            throw new IOException("Use an empty folder or the same StG setup installation.");
        string[] lines;
        using (var r = new StreamReader(typeof(StGSetup).Assembly.GetManifestResourceStream("payload")))
            lines = r.ReadToEnd().Split(new[] {'\r','\n'}, StringSplitOptions.RemoveEmptyEntries);
        var files = lines.ToDictionary(line => line.Substring(65), line => line.Substring(0,64));
        files.Add("Uninstall.exe", null);
        var groups = new System.Collections.Generic.Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);
        using (var stream = typeof(StGSetup).Assembly.GetManifestResourceStream("components")) {
            if (stream != null) using (var reader = new StreamReader(stream)) {
                string line;
                while ((line = reader.ReadLine()) != null) {
                    var item = line.Split(new[]{' '}, 2);
                    if (item.Length != 2 || !files.ContainsKey(item[1]) || item[1] == "Uninstall.exe")
                        throw new IOException("Invalid setup component manifest.");
                    groups.Add(item[1], item[0]);
                }
            }
        }
        var offered = groups.Values.Distinct(StringComparer.Ordinal).ToArray();
        var chosen = selection == null ? offered : (selection == "-" ? new string[0] : selection.Split(new[]{','}, StringSplitOptions.RemoveEmptyEntries));
        if (chosen.Any(group => !offered.Contains(group, StringComparer.Ordinal)))
            throw new IOException("An unavailable component was selected.");
        if (!remove && chosen.Any(group => new[]{"recording","rpc","mnk","vfs","kerosene"}.Contains(group))
            && !chosen.Contains("vise", StringComparer.Ordinal))
            throw new IOException("Select the VISE foundation for its recording, input, VFS and mod components.");
        Func<string,bool> wants = name => remove || !groups.ContainsKey(name) || chosen.Contains(groups[name], StringComparer.Ordinal);
        if (!remove && chosen.Contains("vise", StringComparer.Ordinal) &&
            groups.ContainsKey("ViceHook.dll") &&
            new[]{"ViceHook.dll", "ViceHook.dll.disabled", "ViceHook.dll.off"}
                .Any(name => File.Exists(Path.Combine(root, "mods", name))))
            throw new IOException("This installation already has a standalone ViceHook. Use Custom setup without VISE to preserve your existing loader stack.");
        // Retire only the known prior StG executables within the payload journal.
        // A stock or modified executable is never removed.
        var oldNames = new System.Collections.Generic.Dictionary<string,string>();
        if (files.ContainsKey("stg-engine.exe") && files.ContainsKey("stg-launcher.exe")) {
            oldNames.Add("vodka.exe", "FAD5E123235F58E23FBF4950EDFEF512D8DE3126849D4660F2C4539BC6E0AE40");
            oldNames.Add("vodka-launcher.exe", "EE8321903DDD023D41E9A89428DF7D51F00F96002DD621404537D3941223758A");
        }
        if (files.ContainsKey("stg-portable.txt"))
            oldNames.Add("vodka-portable.txt", null);
        foreach (var legacy in oldNames) files.Add(legacy.Key, legacy.Value);
        string payloadId;
        using (var sha = SHA256.Create())
            payloadId = BitConverter.ToString(sha.ComputeHash(System.Text.Encoding.UTF8.GetBytes(
                owner + "\n" + (groups.Count == 0 ? "" : String.Join(",", chosen.OrderBy(group => group, StringComparer.Ordinal)) + "\n") + String.Join("\n", files.OrderBy(item => item.Key, StringComparer.Ordinal)
                    .Select(item => item.Key + "\t" + item.Value)))));
        if (Directory.Exists(journal) && Directory.EnumerateFileSystemEntries(journal).Any()
            && (!File.Exists(stamp) || File.ReadAllText(stamp) != payloadId))
            throw new IOException("Run the matching earlier setup to finish recovery first.");
        long bytes = 0;
        foreach (var item in files) {
            if (!wants(item.Key)) continue;
            var path = Path.Combine(root, item.Key);
            Safe(path);
            if (File.Exists(path)) using (File.Open(path, FileMode.Open, FileAccess.Read, FileShare.None)) {}
            if (remove || oldNames.ContainsKey(item.Key)) continue;
            var input = Path.Combine(src, "app", item.Key);
            bytes += new FileInfo(input).Length;
            if (item.Value != null && Hash(input) != item.Value)
                throw new IOException("Package integrity failure: " + item.Key);
        }
        if (!remove && drive.AvailableFreeSpace < bytes + 67108864)
            throw new IOException("Insufficient space on the installation drive.");
        if (mode == "check") {
            Console.WriteLine("Visual C++: " + VisualCpp() + ", WebView2: " + WebView());
            return 0;
        }
        if (mode == "install") {
            Require("Visual C++ x64", VisualCpp, "https://aka.ms/vc14/vc_redist.x64.exe", "/install /passive /norestart");
            Require("WebView2", WebView, "https://go.microsoft.com/fwlink/p/?LinkId=2124703", "/silent /install");
        } else if (mode == "portable") {
            if (!VisualCpp() || !WebView()) throw new IOException("Portable setup requires Visual C++ x64 and WebView2.");
        } else if (!remove) throw new IOException("Unknown operation.");
        Directory.CreateDirectory(root);
        // The user can launch during prerequisite setup. Hold the same file
        // as the runner through repair and commit. Never unlink the lock.
        Safe(lease);
        bool needLegacy = File.Exists(legacyLease) || File.Exists(legacyPortable) || upgrade;
        using (var heldLegacy = needLegacy
            ? File.Open(legacyLease, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None) : null)
        using (var held = File.Open(lease, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None)) {
        Safe(marker);
        if ((File.Exists(marker) ? File.ReadAllText(marker) : null) != installed ||
            (installed == null && Directory.EnumerateFileSystemEntries(root).Any(p => p != lease && p != legacyLease)))
            throw new IOException("Installation changed during setup. Close the launcher and retry.");
        if (!File.Exists(marker)) File.WriteAllText(marker, owner);
        // Only numbered journal files correspond to embedded entries. No paths from disk.
        var names = files.Keys.OrderBy(n => n, StringComparer.Ordinal).ToArray();
        string done = Path.Combine(journal, "done");
        Safe(done);
        Action recover = () => {
            bool rollback = !File.Exists(done);
            for (int i = 0; i < names.Length; i++) {
                string dest = Path.Combine(root, names[i]), slot = Path.Combine(journal, i.ToString());
                Safe(slot); Safe(slot+".new"); Safe(slot+".add");
                if (rollback && File.Exists(slot)) {
                    File.Delete(dest);
                    File.Move(slot, dest);
                } else if (rollback && File.Exists(slot+".add")) File.Delete(dest);
                File.Delete(slot); File.Delete(slot+".new"); File.Delete(slot+".add");
            }
            // Commit ownership only after all payload slots have committed. If
            // interrupted here, the old marker and done file allow a safe retry.
            string next = Path.Combine(journal, "owner.new");
            Safe(next);
            if (!rollback && upgrade) {
                File.WriteAllText(next, owner);
                File.Replace(next, marker, null);
            }
            File.Delete(next);
            File.Delete(done);
            File.Delete(stamp);
            Directory.Delete(journal);
        };
        if (Directory.Exists(journal)) recover();
        Directory.CreateDirectory(journal);
        try {
            File.WriteAllText(stamp, payloadId);
            for (int i = 0; i < names.Length; i++) {
                string name = names[i], dest = Path.Combine(root, name), slot = Path.Combine(journal, i.ToString());
                if (!wants(name)) continue;
                if (oldNames.ContainsKey(name)) {
                    if (installed != null && !remove && File.Exists(dest) && (upgrade || name == "vodka-portable.txt")) {
                        bool expected = name == "vodka-portable.txt"
                            ? new FileInfo(dest).Length <= 64 && File.ReadAllText(dest).Trim() == "StG Engine"
                            : Hash(dest) == oldNames[name];
                        if (!expected)
                            throw new IOException("Unexpected legacy file. Upgrade with the matching earlier StG setup first: " + name);
                        File.Move(dest, slot);
                    }
                    continue;
                }
                if (!remove && groups.ContainsKey(name) && name.EndsWith(".asi", StringComparison.OrdinalIgnoreCase)
                    && (File.Exists(dest + ".disabled") || File.Exists(dest + ".off")))
                    throw new IOException("An optional mod was disabled at " + name + ". Keep it disabled with Custom setup.");
                if (File.Exists(dest) && files[name] != null) {
                    string current = Hash(dest);
                    if (groups.ContainsKey(name) && !remove && current != files[name])
                        throw new IOException("A different optional component already owns " + name + ". Keep it with Custom setup, or use the launcher component manager to reconcile it.");
                    if (remove && current != files[name]) continue;
                }
                if (!remove) {
                    Directory.CreateDirectory(Path.GetDirectoryName(dest));
                    File.Copy(Path.Combine(src,"app",name), slot+".new");
                    if (files[name] != null && Hash(slot+".new") != files[name]) throw new IOException("Copy failed: " + name);
                }
                if (File.Exists(dest)) File.Move(dest, slot);
                else if (!remove) File.WriteAllText(slot+".add", "");
                if (!remove) File.Move(slot+".new", dest);
            }
            File.WriteAllText(done, "");
        } finally { recover(); }
        if (remove) {
            File.Delete(marker);
            foreach (var dir in names.Select(n => Path.GetDirectoryName(Path.Combine(root,n))).Distinct().OrderByDescending(d => d.Length))
                if (Directory.Exists(dir) && !Directory.EnumerateFileSystemEntries(dir).Any()) Directory.Delete(dir);
        }
        return 0;
        }
    }
    static int Main(string[] args) {
        try {
            using (var mutex = new System.Threading.Mutex(false, @"Local\StG.Setup.8A")) {
                try { if (!mutex.WaitOne(0)) throw new IOException("Another setup is running."); }
                catch (System.Threading.AbandonedMutexException) {}
                try { return Run(args[0], args[1], args.Length > 2 ? args[2] : null); } finally { mutex.ReleaseMutex(); }
            }
        } catch (Exception e) { Console.Error.WriteLine(e.Message); return 1; }
    }
}
