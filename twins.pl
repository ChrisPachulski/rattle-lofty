#!/usr/bin/perl
# Writes cargo/*.rs from src/*.rt: the same code without its contracts. With --check, only compares.
# Files without a twin of their own (src/*.rs) are used by both; cargo/lanes.rs is written by hand.
use strict;
use warnings;
use utf8;
use open qw(:std :encoding(UTF-8));

my $check = @ARGV && $ARGV[0] eq '--check';
my %by_hand = map { $_ => 1 } qw(lanes);
my $group;
$group = qr/\{(?:[^{}]++|(??{ $group }))*\}/;
my $bad = 0;
for my $path (glob 'src/*.rt src/*/*.rt') {
    my ($name) = $path =~ m{^src/(.+)\.rt$};
    mkdir 'cargo/' . $1 if $name =~ m{^(.+)/};
    next if $by_hand{$name};
    my $text = slurp($path);
    $text =~ s/^ghost $group;\n//gm;
    $text =~ s/^#!\[(?:dialect|targets|total)[^\n]*\]\n//gm;
    $text =~ s/^[ ]*#\[(?:total|never_panics|derive\(Drop\))\]\n//gm;
    $text =~ s/^[ ]*prove! $group;\n//gm;
    $text =~ s/^[ ]+(?:requires|ensures)(?: \w+)? $group\n//gm;
    # The opening brace was on a line of its own, under the clauses.
    $text =~ s/^( *(?:pub(?:\(crate\))? )?fn [^{]*?)\n *\{$/$1 {/gm;
    # A macro of cargo/lanes.rs makes a second copy of these, for processors with AVX2.
    $text =~ s/^\/\/ cargo: widened\n(fn [^{]*?$group)\n/widened! {\n$1\n}\n/gm;
    $text =~ s/^use crate::lanes::\{/use crate::lanes::widened;\nuse crate::lanes::{/m if $text =~ /^widened!/m;
    $text =~ s/\n{3,}/\n\n/g;
    $text =~ s/^((?:#\[[^\n]*\]\n)*)((?:pub )?mod (\w+);)$/($name eq 'lib' && -e "src\/$3.rs" ? "#[path = \"..\/src\/$3.rs\"]\n" : '') . $1 . $2/gme;
    $text = "// Written by twins.pl from $path: change that one.\n$text" unless $name eq 'lib';
    $text =~ s/^((?:\/\/![^\n]*\n)+)/$1\n\/\/ Written by twins.pl from src\/lib.rt: change that one.\n/ if $name eq 'lib';
    my $twin = "cargo/$name.rs";
    my $old = -e $twin ? slurp($twin) : '';
    next if $old eq $text;
    if ($check) { print "$twin is not what src/$name.rt makes\n"; $bad = 1; next; }
    open my $out, '>', $twin or die "$twin: $!";
    print $out $text;
    close $out;
}
exit $bad;

sub slurp {
    my ($path) = @_;
    open my $in, '<', $path or die "$path: $!";
    local $/;
    return scalar <$in>;
}
