using System;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Net;
using System.Security.Cryptography;

internal static class SetupLibmpv
{
    private const string Release =
        "https://github.com/mpv-player/mpv/releases/download/v0.42.0/libmpv-v0.42.0-x86_64-w64-mingw32-lgpl.zip";
    private const string Checksum =
        "8e5f77430efc53ef175804ba6618527e3af0448a0dcabf04d3cc72659d1a6fce";
    private const int MaximumDownload = 64 * 1024 * 1024;

    private static int Main(string[] args)
    {
        if (args.Length != 1)
            return 2;

        string staging = null;
        try
        {
            string tools = Path.GetFullPath(args[0]);
            string library = Path.Combine(tools, "libmpv-2.dll");
            if (File.Exists(library))
                return 0;

            staging = Path.Combine(tools, ".libmpv-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(staging);
            string download = Path.Combine(staging, "release.zip");
            Download(download);
            using (var file = File.OpenRead(download))
            using (var sha = SHA256.Create())
            {
                string actual = BitConverter.ToString(sha.ComputeHash(file)).Replace("-", "");
                if (!String.Equals(Checksum, actual, StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("libmpv release checksum mismatch.");
            }

            string stagedLibrary = Path.Combine(staging, "libmpv-2.dll");
            string stagedLicense = Path.Combine(staging, "LICENSE.LGPL");
            using (var archive = ZipFile.OpenRead(download))
            {
                archive.Entries.Single(e => e.Name == "libmpv-2.dll").ExtractToFile(stagedLibrary);
                archive.Entries.Single(e => e.Name == "LICENSE.LGPL").ExtractToFile(stagedLicense);
            }
            File.Copy(stagedLicense, Path.Combine(tools, "libmpv-LICENSE.LGPL.txt"), true);
            File.Move(stagedLibrary, library);
            return 0;
        }
        catch (Exception error)
        {
            Console.Error.WriteLine(error.Message);
            return 1;
        }
        finally
        {
            if (staging != null && Directory.Exists(staging))
                Directory.Delete(staging, true);
        }
    }

    private static void Download(string destination)
    {
        ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
        var request = (HttpWebRequest)WebRequest.Create(Release);
        request.UserAgent = "YTM-Desk-Next-Setup/0.10";
        request.Timeout = 20000;
        request.ReadWriteTimeout = 20000;
        using (var response = (HttpWebResponse)request.GetResponse())
        using (var source = response.GetResponseStream())
        using (var output = File.Create(destination))
        {
            if (!String.Equals(response.ResponseUri.Scheme, Uri.UriSchemeHttps, StringComparison.Ordinal))
                throw new InvalidDataException("libmpv requires HTTPS.");
            var buffer = new byte[64 * 1024];
            int read;
            while ((read = source.Read(buffer, 0, buffer.Length)) > 0)
            {
                if (output.Length + read > MaximumDownload)
                    throw new InvalidDataException("libmpv download exceeds the expected size.");
                output.Write(buffer, 0, read);
            }
        }
    }
}
