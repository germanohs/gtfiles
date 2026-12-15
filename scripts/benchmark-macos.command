#!/usr/bin/perl
# Ensaio reproduzível para uma sessão do macOS com o Finder. Não requer Python.
use strict;
use warnings;
use Digest::SHA qw(sha256_hex);
use File::Temp qw(tempdir);
use FindBin qw($RealBin $RealScript);
use POSIX qw(strftime);
use IO::Handle;
use Fcntl qw(:flock);

die "Execute no Terminal do macOS.\n" unless $^O eq 'darwin' && $> != 0;
$| = 1;
umask 0077;
chdir $RealBin or die "$!";
my ($exe) = grep { -f && -x } map { "$_/GT Files.app/Contents/MacOS/GTFiles" }
    ($RealBin, '/Applications', "$ENV{HOME}/Applications");
die "Coloque GT Files.app ao lado deste arquivo.\n" unless $exe;
open my $lock, '<', "$RealBin/$RealScript" or die "$!";
flock($lock, LOCK_EX | LOCK_NB) or die "Já há uma medição aberta.\n";
delete @ENV{grep { /^GT_/ } keys %ENV};
my @scenarios = @ARGV ? @ARGV : qw(small large cross-small cross-large);
my %seen;
for (@scenarios) {
    die "Use small, large, cross-small ou cross-large uma vez cada.\n"
        if !/^(cross-)?(small|large)$/ || $seen{$_}++;
}
my $out = tempdir(strftime("Copy-%Y%m%d-%H%M%S-XXXXXX",localtime), DIR=>$RealBin);
my $src = "$out/Amostra";
my $mount = "$out/Volume";
my $image = "$out/Destino.sparseimage";
my $mounted = 0;
sub second_volume {
    return if $mounted;
    system('/usr/bin/hdiutil','create','-size','4g','-fs','APFS','-volname','GTFilesTest',
           '-type','SPARSE','-nospotlight',$image) == 0 or die "Falha ao criar imagem APFS\n";
    system('/usr/bin/hdiutil','attach','-nobrowse','-mountpoint',$mount,$image) == 0
        or die "Falha ao montar imagem APFS\n";
    die "A imagem não está em outro volume.\n" unless -d $mount && (stat $mount)[0] != (stat $out)[0];
    $mounted = 1;
}
sub unmount_image {
    return unless $mounted;
    system('/usr/bin/hdiutil','detach',$mount) == 0 or die "Falha ao ejetar $mount\n";
    $mounted = 0;
}
END {
    # No erro preserve a imagem e os dados, inclusive se o Finder ainda estiver copiando.
    my $rc = $?;
    eval { unmount_image() } if $mounted;
    $? = $rc;
}
open my $log, '>', "$out/resumo.txt" or die "$!";
$log->autoflush(1);
sub message {print @_; print $log @_;}
sub write_file {
    my ($p,$data) = @_;
    open my $fh, '>:raw', $p or die "$p $!";
    print $fh $data or die "$!";
    close $fh or die "$!";
}
sub children {
    my ($dir) = @_;
    die "Pasta inválida em $dir" if -l $dir or !-d $dir;
    opendir my $dh, $dir or die "$!";
    my @names = grep {$_ ne '.' && $_ ne '..' && $_ ne '.DS_Store'} readdir $dh;
    closedir $dh;
    return sort @names;
}
my %hash;
my ($files,$size,$scenario);
sub create_sample {
    %hash = ();
    mkdir $src or die "$!";
    if ($files == 1) {
        open my $random, '<:raw', '/dev/urandom' or die "$!";
        open my $dest, '>:raw', "$src/data.bin" or die "$!";
        my $sha = Digest::SHA->new(256);
        for (1..1024) {
            read($random,my $block,1048576) == 1048576 or die "Leitura incompleta";
            print $dest $block or die "$!";
            $sha->add($block);
        }
        close $dest or die "$!";
        close $random;
        $hash{'data.bin'} = $sha->hexdigest;
    } else {
        for my $d (0..99) {
            my $dir = sprintf("p%02d",$d);
            mkdir "$src/$dir" or die "$!";
            for my $f (0..99) {
                my $name = sprintf("%s/arq%02d.txt",$dir,$f);
                my $bytes = sha256_hex($name) x 64;
                write_file("$src/$name",$bytes);
                $hash{$name} = sha256_hex($bytes);
            }
        }
    }
}
sub clean_dir {
    my ($dir) = @_;
    die "Diretório alterado em $dir" if -l $dir or !-d $dir;
    my $meta = "$dir/.DS_Store";
    unlink $meta if !-l $meta && -f $meta;
    rmdir $dir or die "Pasta preservada em $dir ($!)";
}
sub verify {
    my ($root,$cleanup) = @_;
    my @dirs = $files == 1 ? () : children($root);
    my @paths;
    if ($files == 1) {
        @paths = children($root);
    } else {
        die "Quantidade de pastas diferente em $root" unless @dirs == 100;
        for my $dir (@dirs) {
            die "Pasta inesperada $dir" unless $dir =~ /^p[0-9]{2}$/;
            push @paths, map {"$dir/$_"} children("$root/$dir");
        }
    }
    die "Número incorreto de arquivos em $root" unless @paths == $files;
    for my $name (@paths) {
        my $path = "$root/$name";
        die "Arquivo inesperado $path" if !exists $hash{$name} || -l $path || !-f $path || -s $path != $size/$files;
        open my $fh, '<:raw', $path or die "$!";
        die "SHA-256 diferente em $path" if Digest::SHA->new(256)->addfile($fh)->hexdigest ne $hash{$name};
        close $fh;
    }
    if ($cleanup) {
        unlink("$root/$_") == 1 or die "$!" for @paths;
        clean_dir("$root/$_") for @dirs;
        clean_dir($root);
    }
}
message("GT Files × Finder | APFS | 1 aquecimento + 6 rodadas por cenário\n",
        "Permita ao Terminal automatizar o Finder. Não altere as pastas de teste.\n",
        "Resultados em $out\n");
my $osa = "$out/finder.applescript";
write_file($osa, <<'OSA');
use framework "Foundation"
use scripting additions
on run argv
    set srcFolder to POSIX file (item 1 of argv) as alias
    set dstFolder to POSIX file (item 2 of argv) as alias
    set secondsLimit to (item 3 of argv) as integer
    set benchClock to current application's NSProcessInfo's processInfo()
    with timeout of secondsLimit seconds
        tell application "Finder" to get name of srcFolder
        tell application "Finder" to get name of dstFolder
        set t0 to (benchClock's systemUptime()) as real
        tell application "Finder" to duplicate srcFolder to dstFolder
        set t1 to (benchClock's systemUptime()) as real
    end timeout
    return round ((t1 - t0) * 1000)
end run
OSA
write_file("$out/GTFiles.conf",'{"OperationProfileVersion":2,"CopyScanners":32,"CopyWorkers":8}');
my @apps = ('GT Files','Finder');
open my $csv, '>', "$out/parcial.csv" or die "$!";
$csv->autoflush(1);
print $csv "scenario,round,order,program,time_ms,files,bytes,sha256\n";
sub gt_files {
    my ($dst,$n) = @_;
    local $ENV{GT_SCENE} = "copy";
    local $ENV{GT_CONFIG} = "$out/GTFiles.conf";
    local $ENV{GT_SCREENSHOT} = "$out/GT.png";
    local $ENV{GT_COPY_SRC} = $src;
    local $ENV{GT_COPY_DST} = $dst;
    my $path = "$out/gt-$scenario-$n.log";
    {
        open my $saved, '>&', \*STDERR or die "$!";
        open STDERR, '>', $path or die "$!";
        my $status = system {$exe} $exe, $dst;
        open STDERR, '>&', $saved or die "$!";
        die "GT Files não concluiu. Veja $path\n" if $status;
    }
    open my $fh, '<', $path or die "$!";
    while (<$fh>) {
        return $1 if /GT_BENCH wall_ms=(\d+) motor_ms=\d+ arquivos=$files bytes=$size erros=0 threads=32\/8\b/;
    }
    die "Medição inválida do GT Files. Veja $path\n";
}
sub finder {
    my ($dst) = @_;
    open my $fh,'-|','/usr/bin/osascript',$osa,$src,$dst,'600' or die "$!";
    my $ms = <$fh>;
    close $fh or die "Falha ao automatizar o Finder. Verifique a permissão do Terminal.\n";
    die "Tempo inválido do Finder" unless defined($ms) && $ms =~ /^\d+$/;
    return 0+$ms;
}
for my $label (@scenarios) {
    $scenario = $label;
    my $cross = $label =~ /^cross-/ ? 1 : 0;
    ($files,$size) = $label =~ /large$/ ? (1,1073741824) : (10000,40960000);
    message("\n$label | $files arquivo(s), $size bytes\n");
    second_volume() if $cross;
    my $work = $cross ? $mount : $out;
    create_sample();
    verify($src,0);
    my %times;
    for my $n (0..6) {
        my $order = 0;
        for my $app ($n % 2 ? @apps : reverse @apps) {
            my $dst = tempdir("copia-XXXXXX",DIR=>$work);
            die "Volume incorreto" if (((stat $dst)[0] != (stat $src)[0]) != $cross);
            message(($n ? "Rodada $n/6" : "Aquecimento"),"  $app ... ");
            my $ms = $app eq 'Finder' ? finder($dst) : gt_files($dst,$n);
            verify("$dst/Amostra",1);
            clean_dir($dst);
            message("$ms ms  SHA-256 OK\n");
            next unless $n;
            push @{$times{$app}}, $ms;
            print $csv join(',', $scenario,$n,++$order,$app,$ms,$files,$size,'OK'),"\n" or die "$!";
        }
    }
    verify($src,1);
    for my $app (@apps) {
        my @t = sort {$a <=> $b} @{$times{$app}};
        my $median = ($t[2]+$t[3])/2;
        message("Mediana de $app   $median ms\n");
    }
}
close $csv or die "$!";
if ($mounted) {
    unmount_image();
    unlink $image or die "Imagem preservada em $image";
}
rename "$out/parcial.csv","$out/macos.csv" or die "$!";
message("Todas as cópias foram verificadas. Resultados em $out/macos.csv\n");
