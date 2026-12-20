// One offline download. The selected per-user MSI still owns install, upgrade and removal.
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;

[assembly: AssemblyTitle("Click for Keeps Setup")]
[assembly: AssemblyProduct("Click for Keeps")]
[assembly: AssemblyCompany("Team One Big Sofa")]
[assembly: AssemblyVersion("1.4.14.0")]
[assembly: AssemblyInformationalVersion("1.4.14")]

internal static class Setup
{
    [DllImport("kernel32.dll")]
    private static extern ushort GetUserDefaultUILanguage();

    // Mirror src/i18n.rs. Do not use the user's date/number format or location.
    internal static string Package(ushort uiLanguage)
    {
        return (uiLanguage & 0x03ff) == 0x12 ? "ko-kr.msi" : "en-us.msi";
    }

    [STAThread]
    private static int Main()
    {
        string package = Package(GetUserDefaultUILanguage());
        string dir = Path.Combine(Path.GetTempPath(), "ClickForKeeps-" + Guid.NewGuid().ToString("N"));
        string path = Path.Combine(dir, "Click for Keeps.msi");
        bool created = false;
        try
        {
            Directory.CreateDirectory(dir);
            using (Stream source = Assembly.GetExecutingAssembly().GetManifestResourceStream(package))
            using (var output = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None))
            {
                created = true;
                source.CopyTo(output);
            }
            var command = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "msiexec.exe"),
                "/i \"" + path + "\" /norestart") { UseShellExecute = false, WorkingDirectory = dir };
            using (var installer = Process.Start(command))
            {
                installer.WaitForExit();
                return installer.ExitCode;
            }
        }
        catch (Exception error)
        {
            string message = package == "ko-kr.msi" ? "설치 프로그램을 열지 못했어요." : "Could not start Windows Installer.";
            MessageBox.Show(message + Environment.NewLine + error.Message, "Click for Keeps",
                MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1603;
        }
        finally
        {
            try
            {
                if (created) File.Delete(path);
                Directory.Delete(dir, false);
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }
}
