#!/usr/bin/perl
# Coloque bench_macos_search ao lado deste script. O CSV mede os dois processos
# completos. O tempo interno GT_SEARCH no stderr serve apenas para diagnóstico.
use strict;
use warnings;
use Cwd qw(abs_path);
use Fcntl qw(O_WRONLY O_CREAT O_EXCL LOCK_EX LOCK_NB);
use File::Temp qw(tempdir);
use FindBin qw($RealBin);
use Time::HiRes qw(clock_gettime CLOCK_MONOTONIC);

$| = 1;
umask 0077;
my $gt = "$RealBin/bench_macos_search";
my $md = '/usr/bin/mdfind';
die "Use o Terminal do macOS como usuário comum.\n" unless $^O eq 'darwin' && $> != 0;
die "Confira os executáveis $gt e $md.\n" unless -x $gt && -x $md;
my $base = abs_path($ENV{HOME}) . '/GTFiles-Bench';
mkdir $base unless -e $base;
die "Pasta de trabalho inválida.\n" if -l $base || !-d $base;

my $resume = @ARGV == 2 && $ARGV[0] eq '--resume' && $ARGV[1] =~ /\ABusca-[A-Za-z0-9_]{8}\z/;
die "Uso: $0 [--resume Busca-XXXXXXXX]\n" if @ARGV && !$resume;
my $run = $resume ? "$base/$ARGV[1]" : tempdir('Busca-XXXXXXXX', DIR => $base);
my $src = "$run/Amostra";
my $report = "$run/macos-search.csv";
die "Escolha uma amostra pendente.\n" if -l $run || !-d $run || -e $report;
open my $lock, '<', $run or die "$run $!";
flock($lock, LOCK_EX | LOCK_NB) or die "Amostra em uso.\n";
print "Medição em $run\n";
my ($common, $needle) = ('violetarchive', 'cobaltharvest');
my $body = "The project team reviewed the new reports, updated the inventory, and confirmed the delivery dates.\n" x 44;
my (@all, @hits, @dirs);

sub sample {
    my ($i) = @_;
    my $tag = $i % 100 == 42 ? $needle : 'standard';
    return substr("Document $i for $common with the tag $tag.\n$body", 0, 4095) . "\n";
}

sub write_new {
    my ($path, $data) = @_;
    sysopen my $fh, $path, O_WRONLY | O_CREAT | O_EXCL, 0600 or die "$path $!";
    print $fh $data or die "$path $!";
    close $fh or die "$path $!";
}

# Validação byte a byte também ao retomar uma execução que aguardava o índice.
sub verify_source {
    for my $dir ($run, $src, @dirs) {
        die "Pasta inválida em $dir\n" if -l $dir || !-d $dir;
    }
    for my $i (0 .. $#all) {
        my $path = $all[$i];
        die "Arquivo inesperado em $path\n" if -l $path || !-f $path || -s $path != 4096;
        open my $fh, '<:raw', $path or die "$path $!";
        local $/;
        die "Arquivo alterado em $path\n" unless <$fh> eq sample($i);
    }
}

mkdir $src or die "$src $!" unless $resume;
for my $d (0 .. 99) {
    my $dir = sprintf('%s/p%02d', $src, $d);
    mkdir $dir or die "$dir $!" unless $resume;
    push @dirs, $dir;
    for my $f (0 .. 99) {
        my $path = sprintf('%s/arq%02d.txt', $dir, $f);
        write_new($path, sample(100 * $d + $f)) unless $resume;
        push @all, $path;
        push @hits, $path if $f == 42;
    }
}
verify_source();

sub query {
    my ($app, $word) = @_;
    my @cmd = $app eq 'GT Files' ? ($gt, $src, $word)
        : ($md, '-onlyin', $src, qq(kMDItemTextContent == "*$word*"cd));
    my $start = clock_gettime(CLOCK_MONOTONIC);
    open my $pipe, '-|', @cmd or die "$app $!";
    my @paths = <$pipe>;
    close $pipe or die "Falha ao executar $app ($?).\n";
    my $us = int((clock_gettime(CLOCK_MONOTONIC) - $start) * 1_000_000 + 0.5);
    chomp @paths;
    return ($us, [sort @paths]);
}

sub same_paths {
    my ($got, $expected) = @_;
    return 0 unless @$got == @$expected;
    for my $i (0 .. $#$expected) {
        return 0 if $got->[$i] ne $expected->[$i];
    }
    return 1;
}

my $deadline = clock_gettime(CLOCK_MONOTONIC) + 300;
while (1) {
    my (undef, $paths) = query('Spotlight', $common);
    print "Spotlight encontrou ", scalar(@$paths), " de 10000 arquivos de controle.\n";
    last if same_paths($paths, \@all);
    if (clock_gettime(CLOCK_MONOTONIC) >= $deadline) {
        my ($name) = $run =~ m{/([^/]+)$};
        die "Índice incompleto. Aguarde a indexação e repita com --resume $name\n";
    }
    sleep 5;
}

my @apps = ('GT Files', 'Spotlight');
my $csv = "round,order,program,time_us,files,hits,verified\n";
my %times;
for my $round (0 .. 6) {
    my $order = 0;
    for my $app ($round % 2 ? @apps : reverse @apps) {
        my ($us, $paths) = query($app, $needle);
        die "$app devolveu uma lista diferente do gabarito. Medição descartada.\n"
            unless same_paths($paths, \@hits);
        print ($round ? "Rodada $round/6" : "Aquecimento");
        print "  $app  $us µs  100 caminhos conferidos\n";
        next unless $round;
        push @{$times{$app}}, $us;
        $csv .= join(',', $round, ++$order, $app, $us, 10000, 100, 'OK') . "\n";
    }
}
verify_source();
write_new($report, $csv);
for my $app (@apps) {
    my @t = sort { $a <=> $b } @{$times{$app}};
    printf "Mediana %s  %.4f ms\n", $app, ($t[2] + $t[3]) / 2000;
}
print "Resultados em $report\n";
# Somente os arquivos gerados e conferidos. Preserva itens adicionais.
unlink $_ or warn "$_ $!" for @all;
rmdir $_ or warn "Pasta preservada em $_\n" for (@dirs, $src);
