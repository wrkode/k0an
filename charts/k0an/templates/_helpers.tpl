{{- define "k0an.name" -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "k0an.selectorLabels" -}}
app.kubernetes.io/name: k0an
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "k0an.labels" -}}
{{ include "k0an.selectorLabels" . }}
app.kubernetes.io/part-of: k0an
app.kubernetes.io/version: {{ regexReplaceAll "[-_.]+$" (.Values.image.tag | default .Chart.AppVersion | trunc 63) "" | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | quote }}
{{- end -}}
