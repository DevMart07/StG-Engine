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
    // Exact 0.9.7 members from the reviewed dev.14 Recommended payload.
    static readonly System.Collections.Generic.Dictionary<string,string> Dev14Vise =
        new System.Collections.Generic.Dictionary<string,string>(StringComparer.OrdinalIgnoreCase) {
        {"vise_core.dll", "DB3E5C593E59865D51EB7619873FC8BD6BFC9089377F1534D3E2AA052B435C0E"},
        {"xinput1_4.dll", "BD1106B3AB66C4A902D23BD49E8696B08C7A7633D85D8511D309F87137323D6D"},
        {"ViceHook.dll", "2A8D9D238E3DA2A074D01C17E3930D58F514FB9053D596813E0A2BAE6BE58F12"},
        {"vise-bundle.json", "65C84826092F808C124438F900E086F94C2D44979A813E2F5241DEC32A299E86"},
        {@"plugins\vise-mnk.asi", "661A4B0B8E11AE93864DDE8E4AF5C4DAC7D16B83FB2DB393198F123B86104316"},
        {@"plugins\vise-vfs.asi", "AC7CB4A1170B564B922FE9D0EC7A910EAFC1DB81E2D14E47EAD0B3AEBEBC8C3D"}
    };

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
        const string owner = "StG Engine 0.1.0-rc.7";
        bool remove = mode == "remove";
        Safe(marker);
        Safe(journal);

        // A release may explicitly accept an earlier owned setup. Never adopt developer folders.
        string installed = File.Exists(marker) ? File.ReadAllText(marker) : null;
        bool upgrade = !remove && (installed == "StG Engine 0.1.0-dev.8A" || installed == "StG Engine 0.1.0-dev.8B" || installed == "StG Engine 0.1.0-dev.8C" || installed == "StG Engine 0.1.0-dev.8D" || installed == "StG Engine 0.1.0-dev.9" || installed == "StG Engine 0.1.0-dev.10" || installed == "StG Engine 0.1.0-dev.11" || installed == "StG Engine 0.1.0-dev.11.1" || installed == "StG Engine 0.1.0-dev.11.2" || installed == "StG Engine 0.1.0-dev.12" || installed == "StG Engine 0.1.0-dev.12.1" || installed == "StG Engine 0.1.0-dev.13" || installed == "StG Engine 0.1.0-dev.13.1" || installed == "StG Engine 0.1.0-dev.14" || installed == "StG Engine 0.1.0-dev.14.1" || installed == "StG Engine 0.1.0-dev.14.2" || installed == "StG Engine 0.1.0-dev.14.4" || installed == "StG Engine 0.1.0-rc.1" || installed == "StG Engine 0.1.0-rc.2" || installed == "StG Engine 0.1.0-rc.3" || installed == "StG Engine 0.1.0-rc.4" || installed == "StG Engine 0.1.0-rc.5" || installed == "StG Engine 0.1.0-rc.6") && installed != owner;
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
        // Exact intersection of the prior StG Recommended 0.9.10 package
        // and the new managed component slots. Unknown local files never match.
        var previousVise = new System.Collections.Generic.Dictionary<string, System.Collections.Generic.HashSet<string>>(StringComparer.OrdinalIgnoreCase);
        using (var prior = new StreamReader(typeof(StGSetup).Assembly.GetManifestResourceStream("previous-vise"))) {
            string row;
            while ((row = prior.ReadLine()) != null) {
                var name = row.Substring(65);
                if (!previousVise.ContainsKey(name))
                    previousVise.Add(name, new System.Collections.Generic.HashSet<string>(StringComparer.OrdinalIgnoreCase));
                previousVise[name].Add(row.Substring(0, 64));
            }
        }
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
        if (!remove && chosen.Any(group => new[]{"recording","rpc","mnk","vfs","luau","kerosene"}.Contains(group))
            && !chosen.Contains("vise", StringComparer.Ordinal))
            throw new IOException("Select the VISE foundation for its recording, input, VFS and mod components.");
        const string parkedRecorder = @"plugins\Vise_Performance_Diagnostics.asi.stg-off";
        string activeRecorder = Path.Combine(root, @"plugins\Vise_Performance_Diagnostics.asi");
        Safe(activeRecorder);
        var previousRecorder = new System.Collections.Generic.Dictionary<string,string>(StringComparer.OrdinalIgnoreCase) {
            {@"diagnostics\tools\PresentMon-2.5.1-x64.exe", "9BEC3083069F58F911E6A512F4806DB51A27BD096103087BC1D05EF54C80A191"},
            {@"diagnostics\Start-SessionCapture.ps1", "6ACC1D31AF364867719B4D7AAD559FAECB1CB23C220F9BC83892DC7C8E4DD67D"},
            {@"diagnostics\Finish-Route.ps1", "165A1748B14F933C311BD0C844800F0A73380483D861CF415766DF59ACC0162A"},
            {@"diagnostics\Session-Status.ps1", "09084D593FFA9DD9EA910C51FF8B13951F520295CD48FE84514BC227A8763D0D"},
            {@"diagnostics\Analyze-Session.ps1", "83F0601106C1EEAB3914D1CA49DFE1CBEFF68CA26F28FC864BB1ACAA4D90EFDE"},
            {@"diagnostics\Analyze-FinalDiagnostics.ps1", "4BC14EC82A72CA801842E7592D2987318C802D9CB81A2A47C594E2F79FEC05EB"},
            {@"diagnostics\SessionAnalysis.cs", "D0C4ECCA9DB9BCE56A9C995DC1B21AC9CE16FFF49400087F6F8CB7824CBE2D52"},
            {@"diagnostics\Mark-Route.ps1", "FBBA20656E5067DD5F432754B34C319841D8C2ECC904BE1FFBF065B94E6253A2"},
            {@"diagnostics\ViseCaptureController.exe", "C5CA8172A927F5D940A2D095BDB375FA794C2C1119C248EC8EE6252941B54D41"},
            {@"diagnostics\Vise_Performance_Diagnostics.asi", "35C7BAD761EC9782E952C2F465A1EE9E3BA43AA1A8AD180A527C912C14F67026"},
            {@"plugins\Vise_Performance_Diagnostics.asi.stg-off", "35C7BAD761EC9782E952C2F465A1EE9E3BA43AA1A8AD180A527C912C14F67026"},
        };
        const string radioStations = @"plugins\Vise_RPC_V2_RadioStations.txt";
        string stations = Path.Combine(root, radioStations);
        Safe(stations);
        bool hasStationList = File.Exists(stations);
        if (!remove && chosen.Contains("rpc", StringComparer.Ordinal)) {
            foreach (string name in new[]{@"Vise_RPC_V2.asi", @"mods\Vise_RPC_V2.asi", @"plugins\Vise_RPC_V2.asi.stg-off"}) {
                string other = Path.Combine(root, name);
                Safe(other);
                if (File.Exists(other)) throw new IOException("Resolve the extra or parked Rich Presence plugin before setup.");
            }
        }
        bool hasActiveRecorder = File.Exists(activeRecorder);
        if (!remove && chosen.Contains("recording", StringComparer.Ordinal) && hasActiveRecorder &&
            (!files.ContainsKey(parkedRecorder) || Hash(activeRecorder) != files[parkedRecorder] ||
             File.Exists(Path.Combine(root, parkedRecorder))))
            throw new IOException("An active recording plugin already exists. Use Custom setup without Recording to preserve your recorder.");
        // Keep the active loader choices across repair and upgrades. A parked
        // file may only stand in for the exact same reviewed payload member.
        // Setup must preserve a newer or manually installed achievement mod.
        // Component updates belong to the launcher, and parked copies stay parked.
        const string achievementsDll = @"mods\Achievements.dll";
        if (!remove && installed != null && chosen.Contains("achievements", StringComparer.Ordinal)) {
            string target = Path.Combine(root, achievementsDll);
            var locations = new[]{target, target + ".off", target + ".disabled",
                Path.Combine(root, "mods", ".disabled", "Achievements.dll")};
            bool preservePack = false;
            foreach (string location in locations) {
                Safe(location);
                if (File.Exists(location) && (location != target || Hash(location) != files[achievementsDll]))
                    preservePack = true;
            }
            if (preservePack) {
                Console.WriteLine("Keeping the installed Achievements mod and its license.");
                chosen = chosen.Where(group => group != "achievements").ToArray();
            }
        }
        var parkedChoices = new System.Collections.Generic.HashSet<string>(StringComparer.OrdinalIgnoreCase);
        if (!remove && installed != null) {
            foreach (var name in groups.Keys.Where(name => chosen.Contains(groups[name], StringComparer.Ordinal) &&
                (name == "xinput1_4.dll" || name.EndsWith(".asi", StringComparison.OrdinalIgnoreCase) || name == @"mods\Achievements.dll"))) {
                string dest = Path.Combine(root, name);
                var candidates = new[]{dest + ".off", dest + ".disabled",
                    Path.Combine(Path.GetDirectoryName(dest), ".disabled", Path.GetFileName(dest))};
                foreach (string candidate in candidates) {
                    Safe(candidate);
                    if (!File.Exists(candidate)) continue;
                    if (File.Exists(dest) || !parkedChoices.Add(name) || Hash(candidate) != files[name])
                        throw new IOException("Resolve the changed or duplicate disabled component before setup: " + name);
                }
            }
        }
        Func<string,bool> wants = name => remove || ((!groups.ContainsKey(name) ||
            chosen.Contains(groups[name], StringComparer.Ordinal)) &&
            !parkedChoices.Contains(name) &&
            !(hasActiveRecorder && StringComparer.OrdinalIgnoreCase.Equals(name, parkedRecorder)) &&
            !(hasStationList && StringComparer.OrdinalIgnoreCase.Equals(name, radioStations)));
        if (!remove && chosen.Contains("kerosene", StringComparer.Ordinal) &&
            new[]{@"mods\Kerosene.asi", @"mods\Kerosene.asi.disabled", @"mods\Kerosene.asi.off"}
                .Any(name => File.Exists(Path.Combine(root, name))))
            throw new IOException("This installation already has standalone Kerosene. Keep it with Custom setup, with bundled Kerosene unchecked.");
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
        bool migrateDev14Vise = installed == "StG Engine 0.1.0-dev.14" && upgrade
            && chosen.Contains("vise", StringComparer.Ordinal);
        if (migrateDev14Vise) {
            foreach (var member in Dev14Vise.Keys.Where(name => name.StartsWith(@"plugins\"))) {
                var path = Path.Combine(root, member);
                Safe(path);
                if (!wants(member) && File.Exists(path) && Hash(path) == Dev14Vise[member])
                    throw new IOException("Include the previously installed VISE component in this upgrade, or leave VISE unchecked and update it from Mods: " + member);
            }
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
        string backupId = Path.Combine(journal, "backup-id");
        Safe(backupId);
        Action recover = () => {
            bool rollback = !File.Exists(done);
            string backup = null;
            if (!rollback && !remove && File.Exists(backupId)) {
                Guid id;
                if (!Guid.TryParseExact(File.ReadAllText(backupId), "N", out id))
                    throw new IOException("Invalid setup rollback identifier.");
                backup = Path.Combine(root, ".stg-setup-rollback-" + id.ToString("N"));
                Safe(backup);
                Directory.CreateDirectory(backup);
                if (installed != null && !File.Exists(Path.Combine(backup, "previous-owner.txt")))
                    File.WriteAllText(Path.Combine(backup, "previous-owner.txt"), installed);
            }
            for (int i = 0; i < names.Length; i++) {
                string dest = Path.Combine(root, names[i]), slot = Path.Combine(journal, i.ToString());
                Safe(slot); Safe(slot+".new"); Safe(slot+".add");
                if (rollback && File.Exists(slot)) {
                    File.Delete(dest);
                    File.Move(slot, dest);
                } else if (rollback && File.Exists(slot+".add")) File.Delete(dest);
                if (backup != null && File.Exists(slot)) {
                    string saved = Path.Combine(backup, "previous", names[i]);
                    Safe(saved);
                    Directory.CreateDirectory(Path.GetDirectoryName(saved));
                    File.Move(slot, saved);
                }
                if (backup != null && File.Exists(slot+".add")) {
                    string addition = Path.Combine(backup, "created", names[i]);
                    Safe(addition);
                    Directory.CreateDirectory(Path.GetDirectoryName(addition));
                    File.WriteAllText(addition, files[names[i]] ?? Hash(dest));
                }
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
            File.Delete(stamp); File.Delete(backupId);
            Directory.Delete(journal);
        };
        if (Directory.Exists(journal)) recover();
        Directory.CreateDirectory(journal);
        try {
            File.WriteAllText(stamp, payloadId);
            if (!remove && installed != null) File.WriteAllText(backupId, Guid.NewGuid().ToString("N"));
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
                if (!remove && groups.ContainsKey(name) &&
                    (name.EndsWith(".asi", StringComparison.OrdinalIgnoreCase) || name == @"mods\Achievements.dll")
                    && (File.Exists(dest + ".disabled") || File.Exists(dest + ".off") ||
                        File.Exists(Path.Combine(Path.GetDirectoryName(dest), ".disabled", Path.GetFileName(dest)))))
                    throw new IOException("An optional mod was disabled at " + name + ". Keep it disabled with Custom setup.");
                if (File.Exists(dest) && files[name] != null) {
                    string current = Hash(dest);
                    string previous;
                    bool reviewedMigration = migrateDev14Vise &&
                        Dev14Vise.TryGetValue(name, out previous) && current == previous;
                    bool reviewedRecorderUpgrade = installed == "StG Engine 0.1.0-dev.14.2"
                        && previousRecorder.TryGetValue(name, out previous) && current == previous;
                    bool reviewedRpcUpgrade = installed != null &&
                        name == @"plugins\Vise_RPC_V2.asi" &&
                        (current == "B42758615C97BFAF7E3F3A76CA23CB4C73CBC0FEDE89AF8DAB19EA335961B460" || current == "CAC86950D3CDB6E54C78BF1A5D461165F07C1BDC87FF0B64845DEFBF5E82F5E1") &&
                        files[name] == "9C1EE49A1755DF875EDF5B8831036E0835397557C60C3B50A6194CCC0C1794AA";
                    bool reviewedSaveHelper = installed == "StG Engine 0.1.0-dev.14.4" &&
                        name == @"diagnostics\Start-SessionCapture.ps1" &&
                        current == "36E5580E14D571119AEFC9C58BA4DDEF3B84E27269B88ED7FECE3D10FF8C0227" &&
                        files[name] == "DB6E4A7A906996F516EFC12EFB3832112A6533BB8B5201B20C7C0623F6C3B710";
                    System.Collections.Generic.HashSet<string> allowed;
                    bool reviewedViseReceipt = installed != null && chosen.Contains("vise", StringComparer.Ordinal)
                        && previousVise.TryGetValue(name, out allowed) && allowed.Contains(current);
                    if (groups.ContainsKey(name) && !remove && current != files[name] &&
                        !reviewedMigration && !reviewedRecorderUpgrade && !reviewedRpcUpgrade && !reviewedSaveHelper && !reviewedViseReceipt)
                        throw new IOException("A different optional component already owns " + name + ". Keep it with Custom setup, or use the launcher component manager to reconcile it.");
                    if (remove && current != files[name]) continue;
                    if (!remove && current == files[name]) continue;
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
