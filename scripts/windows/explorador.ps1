# Copia e apaga com o motor do Explorador de Arquivos (IFileOperation, a interface que o proprio
# Explorador chama em Copiar/Colar e Excluir). Só escreve em Z:\Programacao\Rust\GTFiles\target\bench\win-dst.
param([string]$Set = 'pequenos', [int]$Rounds = 3, [switch]$ComJanela)
$src = "C:\gt-bench\src\$Set"; $dst = 'Z:\Programacao\Rust\GTFiles\target\bench\win-dst'; $copy = "$dst\$Set"
if (-not $copy.StartsWith('Z:\Programacao\Rust\GTFiles\target\bench\win-dst\')) { throw 'destino fora de Z:\Programacao\Rust\GTFiles\target\bench\win-dst' }
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ShellOp {
    [ComImport, Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IShellItem { }
    [ComImport, Guid("947aab5f-0a5c-4c13-b4d6-4bf7836fc9f8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IFileOperation {
        uint Advise(IntPtr sink);
        void Unadvise(uint cookie);
        void SetOperationFlags(uint flags);
        void SetProgressMessage([MarshalAs(UnmanagedType.LPWStr)] string message);
        void SetProgressDialog(IntPtr dialog);
        void SetProperties(IntPtr props);
        void SetOwnerWindow(IntPtr hwnd);
        void ApplyPropertiesToItem(IShellItem item);
        void ApplyPropertiesToItems(IntPtr items);
        void RenameItem(IShellItem item, [MarshalAs(UnmanagedType.LPWStr)] string name, IntPtr sink);
        void RenameItems(IntPtr items, [MarshalAs(UnmanagedType.LPWStr)] string name);
        void MoveItem(IShellItem item, IShellItem dest, [MarshalAs(UnmanagedType.LPWStr)] string name, IntPtr sink);
        void MoveItems(IntPtr items, IShellItem dest);
        void CopyItem(IShellItem item, IShellItem dest, [MarshalAs(UnmanagedType.LPWStr)] string name, IntPtr sink);
        void CopyItems(IntPtr items, IShellItem dest);
        void DeleteItem(IShellItem item, IntPtr sink);
        void DeleteItems(IntPtr items);
        void NewItem(IShellItem dest, uint attrs, [MarshalAs(UnmanagedType.LPWStr)] string name, [MarshalAs(UnmanagedType.LPWStr)] string template, IntPtr sink);
        void PerformOperations();
        [return: MarshalAs(UnmanagedType.Bool)] bool GetAnyOperationsAborted();
    }
    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
    static extern void SHCreateItemFromParsingName(string path, IntPtr ctx, [In] ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out IShellItem item);
    static IShellItem Item(string path) {
        Guid iid = new Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"); IShellItem item;
        SHCreateItemFromParsingName(path, IntPtr.Zero, ref iid, out item); return item;
    }
    static IFileOperation New(uint flags) {
        var op = (IFileOperation)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("3ad05575-8857-4850-9277-11b85bdb8e09")));
        op.SetOperationFlags(flags); return op;
    }
    public static bool Copy(string src, string destDir, uint flags) {
        var op = New(flags); op.CopyItem(Item(src), Item(destDir), null, IntPtr.Zero); op.PerformOperations(); return op.GetAnyOperationsAborted();
    }
    public static bool Delete(string path, uint flags) {
        var op = New(flags); op.DeleteItem(Item(path), IntPtr.Zero); op.PerformOperations(); return op.GetAnyOperationsAborted();
    }
}
'@
# 0x0614 = sem nenhuma janela nem pergunta (o caso mais favoravel ao Explorador).
# 0x0210 = como no Explorador: janela de progresso, sem perguntas de confirmacao.
$flags = if ($ComJanela) { 0x0210 } else { 0x0614 }
function Ms([scriptblock]$b) { [int](Measure-Command $b).TotalMilliseconds }
Get-ChildItem $src -Recurse -File | % { $s = [IO.File]::OpenRead($_.FullName); $s.CopyTo([IO.Stream]::Null); $s.Dispose() }
foreach ($r in 1..$Rounds) {
    if (Test-Path $copy) { throw "$copy ja existe" }
    $c = Ms { $script:ab = [ShellOp]::Copy($src, $dst, $flags) }
    $n = (Get-ChildItem $copy -Recurse -File -Force | Measure-Object Length -Sum) | % { "$($_.Count)/$($_.Sum)" }
    $d = Ms { $script:ab2 = [ShellOp]::Delete($copy, $flags) }
    Write-Output "explorador`t$Set`t$r`tcopia_ms $c`texclusao_ms $d`titens $n`tabortou $ab/$ab2`tsobrou $(Test-Path $copy)"
}
