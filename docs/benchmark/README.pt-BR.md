# GT Files · Desempenho

[English](README.md) · **Português** · [GT Files](../../README.pt-BR.md)

## Uso e desempenho no Linux

[Testes da versão em desenvolvimento, 26 de dezembro de 2026](estudos/usabilidade-desempenho-2026-12-26.md) · Duplicação, perfil Maquina DEV, navegação, pesquisa, cópia e recuperação de falhas.

## Abertura no Wayland

Em 26 de dezembro de 2026, abrimos cada versão para Linux x64 cinco vezes em uma sessão virtual do KWin. As duas abriram a mesma pasta com 100 mil arquivos de texto vazios em tmpfs, com janela de 1200 × 800 e a busca por atualizações desligada. Invertemos a ordem das versões a cada rodada.

| Mediana por processo | 0.0.20 | 2.0.0 |
|---|---:|---:|
| Tempo de CPU nos três primeiros segundos | 350 ms | 600 ms |
| Memória residente após três segundos | 185,1 MiB | 253,4 MiB |

O tempo de CPU soma o tempo de usuário e de sistema em `/proc/PID/stat`. A memória vem de `VmRSS` em `/proc/PID/status`. Os valores descrevem o consumo de recursos em uma máquina. O teste não mede quanto tempo a janela leva para responder. [Medições por rodada](estudos/interface-wayland-2026-12-26.csv)

[Histórico de testes das séries anteriores](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/README.pt-BR.md)
